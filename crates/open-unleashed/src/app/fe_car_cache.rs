//! ISS36-VRAM-REUSE (port-side resource management, not the original's code): the front end keeps the last few car previews it let go
//! uploaded, so scrolling back to a car shown a moment ago takes its model again instead of loading and uploading it anew.
//!
//! The original's 3-D car widget deletes its car and builds the next from the files at every change (0x4BFFD0 -> 0x4D1160); the port
//! did the same and, until ISS36-VRAM-LEAK, never gave the old one's video memory back. Nothing drawn changes here:
//!
//! * the key is everything the upload is made from ([`FeCarKey`]: the model file, the body style and its overlay, the paint, the race
//!   number, the plate's name, the reflection passes and their specular maps, the HD-texture / rounded-part levels E41 / E42 the twins
//!   were built at); the HD pack itself is one per run;
//! * a car goes into the cache only when its GPU side is still what its upload made ([`nfs_game::world::CarModel::gpu_state`] equal
//!   to the copy taken right after the upload: never crushed, no damage page rewritten, its roof never moved, no live twin built since),
//!   and what is handed out again is that copy (lids, doors, easers as a fresh upload has them), not the model that was on show;
//! * at most [`DEFAULT_CARS`] cars and [`DEFAULT_MIB`] MiB of their video memory (`NFS_FE_CAR_CACHE=<cars>[,<MiB>]`, `0` = off); the
//!   least recently let go is given back first. A race start gives the whole cache back (the race wants the memory; the front end's
//!   cars on show stay as before), and so does a car's upload the GPU ran out of video memory for (PORT-DEVIATION D73, `fe_room.rs`).

use crate::*;
use nfs_game::world::{CarGpuState, CarModel};
use std::collections::HashMap;

/// The most cars the cache keeps: a quick race's list scrolled back and forth over a handful of cars, the dealership's neighbours.
pub(crate) const DEFAULT_CARS: usize = 6;
/// The most video memory the cached cars may hold, MiB: a quick race's cars measured ~21-23 MiB each with the HD pack (pages, BC7 HD
/// twins, E42's refined meshes; `Renderer::set_bytes`), so 6 cars stay near 130 MiB and the byte limit only bites for heavier cars
/// or larger packs - a modest share of the 2-8 GB cards the game meets.
pub(crate) const DEFAULT_MIB: u64 = 256;

/// Everything a front-end car's upload is made from (see the module).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FeCarKey {
    pub(crate) model: String,
    pub(crate) variant: i16,
    pub(crate) swaps: Vec<[i16; 3]>,
    pub(crate) paint: Paint,
    pub(crate) decal: Option<i8>,
    pub(crate) license: String,
    pub(crate) env: (bool, [Option<nfs_renderer::TextureId>; 3]),
    pub(crate) e41: u8,
    pub(crate) e42: u8,
}

/// A bounded store, least recently put out first: at most `max_count` entries and `max_bytes` of their weight.
pub(crate) struct Lru<K, V> {
    entries: Vec<(K, V, u64, u64)>,
    clock: u64,
    pub(crate) max_count: usize,
    pub(crate) max_bytes: u64,
}

impl<K: PartialEq, V> Lru<K, V> {
    pub(crate) fn new(max_count: usize, max_bytes: u64) -> Self {
        Self { entries: Vec::new(), clock: 0, max_count, max_bytes }
    }

    /// The entry under `key`, taken out.
    pub(crate) fn take(&mut self, key: &K) -> Option<V> {
        let k = self.entries.iter().position(|e| e.0 == *key)?;
        Some(self.entries.swap_remove(k).1)
    }

    /// `value` stored under `key` weighing `bytes` (the newest); what no longer fits is handed back, oldest first - `value` itself
    /// when it alone is over the limit or a value is already stored under `key`.
    pub(crate) fn insert(&mut self, key: K, value: V, bytes: u64) -> Vec<V> {
        if self.max_count == 0 || bytes > self.max_bytes || self.entries.iter().any(|e| e.0 == key) {
            return vec![value];
        }
        self.clock += 1;
        self.entries.push((key, value, bytes, self.clock));
        let mut out = Vec::new();
        while self.entries.len() > self.max_count || self.bytes() > self.max_bytes {
            let k = self.entries.iter().enumerate().min_by_key(|(_, e)| e.3).map(|(k, _)| k).expect("not empty");
            out.push(self.entries.swap_remove(k).1);
        }
        out
    }

    /// The entries `keep` says no to, taken out.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&K) -> bool) -> Vec<V> {
        let (kept, out): (Vec<_>, Vec<_>) = std::mem::take(&mut self.entries).into_iter().partition(|e| keep(&e.0));
        self.entries = kept;
        out.into_iter().map(|e| e.1).collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.entries.iter().map(|e| e.2).sum()
    }
}

/// The front end's cache of car previews (see the module).
pub(crate) struct FeCarCache {
    lru: Lru<FeCarKey, CarModel>,
    /// the cars on show now, by their load ([`CarModel::source_id`]): their key, the copy taken right after the upload and its GPU state
    shown: HashMap<u64, (FeCarKey, CarModel, CarGpuState)>,
    /// counts for the log / the probe: cars taken from the cache, uploaded, put in, given back (evicted or refused)
    pub(crate) hits: u64,
    pub(crate) uploads: u64,
    pub(crate) stored: u64,
    pub(crate) released: u64,
}

impl Default for FeCarCache {
    fn default() -> Self {
        let (cars, mib) = nfs_game::config::cfg().nfs_fe_car_cache.as_str().map_or((DEFAULT_CARS, DEFAULT_MIB), parse_limits);
        Self { lru: Lru::new(cars, mib << 20), shown: HashMap::new(), hits: 0, uploads: 0, stored: 0, released: 0 }
    }
}

/// `NFS_FE_CAR_CACHE=<cars>[,<MiB>]` (a missing or unreadable part keeps its default).
fn parse_limits(v: &str) -> (usize, u64) {
    let mut it = v.split(',').map(str::trim);
    let cars = it.next().and_then(|c| c.parse().ok()).unwrap_or(DEFAULT_CARS);
    let mib = it.next().and_then(|m| m.parse().ok()).unwrap_or(DEFAULT_MIB);
    (cars, mib)
}

impl FeCarCache {
    /// The cached car for `key`, if any (now on show: given back to the cache when it is let go). Entries built for other E41 / E42
    /// levels than `key`'s are given back first: they can never be asked for again until the levels come back.
    pub(crate) fn take(&mut self, r: &mut Renderer, live_dirty: bool, key: &FeCarKey) -> Option<CarModel> {
        let stale = self.lru.retain(|k| k.e41 == key.e41 && k.e42 == key.e42);
        self.release(r, live_dirty, stale);
        let m = self.lru.take(key)?;
        self.hits += 1;
        self.show(key.clone(), &m);
        Some(m)
    }

    /// A car just uploaded for `key` is on show.
    pub(crate) fn uploaded(&mut self, key: FeCarKey, m: &CarModel) {
        self.uploads += 1;
        self.show(key, m);
    }

    fn show(&mut self, key: FeCarKey, m: &CarModel) {
        if self.lru.max_count == 0 {
            return;
        }
        if let Some(id) = m.source_id() {
            self.shown.insert(id, (key, m.clone(), m.gpu_state()));
        }
    }

    /// The front end lets `models` go: each one on show from [`Self::take`] / [`Self::uploaded`] whose GPU side is still its upload's
    /// goes into the cache as the copy taken then (the model itself is dropped: the same ids); the rest, and what the cache evicts,
    /// are given back.
    pub(crate) fn let_go(&mut self, r: &mut Renderer, live_dirty: bool, models: impl IntoIterator<Item = CarModel>) {
        let mut gone = Vec::new();
        for m in models {
            let Some((key, copy, state)) = m.source_id().and_then(|id| self.shown.remove(&id)) else {
                gone.push(m);
                continue;
            };
            if m.gpu_state() != state || copy.gpu_state() != state {
                gone.push(m);
                continue;
            }
            let bytes = r.set_bytes(&copy.gpu);
            let out = self.lru.insert(key, copy, bytes);
            // `copy` refused (over the limit, or the same car stored already): the model on show holds the same ids, given back once
            if out.len() == 1 && out[0].source_id() == m.source_id() {
                gone.push(m);
            } else {
                self.stored += 1;
                gone.extend(out);
            }
        }
        self.release(r, live_dirty, gone);
    }

    /// Every cached car given back (a race start: the race wants the video memory).
    pub(crate) fn clear(&mut self, r: &mut Renderer, live_dirty: bool) {
        let all = self.lru.retain(|_| false);
        if !all.is_empty() {
            tracing::info!(target: "res_probe", cars = all.len(), hits = self.hits, uploads = self.uploads, "front-end car cache given back (ISS36-VRAM-REUSE)");
        }
        self.release(r, live_dirty, all);
    }

    fn release(&mut self, r: &mut Renderer, live_dirty: bool, models: Vec<CarModel>) {
        self.released += models.len() as u64;
        App::fe_models_release(r, live_dirty, models);
    }

    /// `(cars, MiB)` held now (the probe).
    pub(crate) fn held(&self) -> (usize, u64) {
        (self.lru.len(), self.lru.bytes() >> 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_least_recently_stored_goes_first_by_count() {
        let mut l: Lru<u32, &str> = Lru::new(2, 1000);
        assert!(l.insert(1, "a", 10).is_empty());
        assert!(l.insert(2, "b", 10).is_empty());
        assert_eq!(l.insert(3, "c", 10), vec!["a"]);
        assert_eq!(l.take(&2), Some("b"));
        assert!(l.insert(2, "b", 10).is_empty(), "taken and stored again: the newest");
        assert_eq!(l.insert(4, "d", 10), vec!["c"]);
        assert_eq!(l.len(), 2);
    }

    #[test]
    fn the_byte_limit_evicts_as_many_as_needed_and_refuses_one_too_big() {
        let mut l: Lru<u32, u32> = Lru::new(10, 100);
        for k in 0..3 {
            assert!(l.insert(k, k, 30).is_empty());
        }
        assert_eq!(l.insert(3, 3, 30), vec![0], "the fourth pushes the first out");
        assert_eq!(l.bytes(), 90);
        assert_eq!(l.insert(9, 9, 70), vec![1, 2]);
        assert_eq!(l.bytes(), 100);
        assert_eq!(l.insert(10, 10, 101), vec![10], "over the limit alone: refused");
        assert_eq!(l.insert(9, 99, 1), vec![99], "a key stored already: refused");
    }

    #[test]
    fn off_keeps_nothing() {
        let mut l: Lru<u32, u32> = Lru::new(0, 1 << 30);
        assert_eq!(l.insert(1, 1, 1), vec![1]);
        assert_eq!(parse_limits("0"), (0, DEFAULT_MIB));
        assert_eq!(parse_limits("3, 128"), (3, 128));
        assert_eq!(parse_limits("x"), (DEFAULT_CARS, DEFAULT_MIB));
    }
}
