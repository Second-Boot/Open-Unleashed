//! ISS36-VRAM-LEAK (port-side resource management, not the original's code): who owns which GPU resource.
//!
//! The original frees a race's textures, models and materials with the race (the sim shutdown 0x4B68F0 undoes the track load,
//! 0x4690F0, and deletes the cars), and the front end's 3-D car widget deletes its car when it shows another. The port's renderer
//! hands out plain table ids, so it is told what to give back: every upload, material and dynamic mesh made while a capture is
//! open ([`crate::Renderer::capture_begin`]) is written down in that capture's [`GpuSet`] (and in every capture beneath it, down
//! to the nearest barrier, [`crate::Renderer::capture_barrier`]); whoever made the capture keeps the set and hands it to
//! [`crate::Renderer::release_set`] when it lets the resources go.
//!
//! Each entry carries the slot's generation as it was handed out: a slot released by another path since (an HD twin replaced by a
//! live pass, a font atlas rebuilt) and perhaps handed to a new owner has a newer generation, and the stale entry does nothing.

/// The resources one owner made: textures, meshes and materials, each `(slot, generation)`.
#[derive(Debug, Clone, Default)]
pub struct GpuSet {
    pub(crate) textures: Vec<(u32, u32)>,
    pub(crate) meshes: Vec<(u32, u32)>,
    pub(crate) materials: Vec<(u32, u32)>,
}

impl GpuSet {
    /// Nothing recorded.
    pub fn is_empty(&self) -> bool {
        self.textures.is_empty() && self.meshes.is_empty() && self.materials.is_empty()
    }

    /// The counts `(textures, meshes, materials)` (the logs).
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.textures.len(), self.meshes.len(), self.materials.len())
    }

    /// Take `other`'s entries into this set (a later upload of the same owner).
    pub fn append(&mut self, mut other: GpuSet) {
        self.textures.append(&mut other.textures);
        self.meshes.append(&mut other.meshes);
        self.materials.append(&mut other.materials);
    }
}

/// The sets of owners dropped without a renderer in hand ([`release_later`]), given back by the next frame.
static LATER: std::sync::Mutex<Vec<GpuSet>> = std::sync::Mutex::new(Vec::new());

/// ISS36-VRAM-LEAK: give `set` back at the end of the next frame handed to the GPU ([`crate::Renderer::render`]) - for an owner
/// that lets go of its resources in its `Drop`, where no renderer is in hand. The frame being drawn may still show them; the next
/// one cannot (their owner is gone). The slots are handed out again after the next [`crate::Renderer::recycle_released`].
pub fn release_later(set: GpuSet) {
    if set.is_empty() {
        return;
    }
    if let Ok(mut l) = LATER.lock() {
        l.push(set);
    }
}

/// The sets [`release_later`] queued so far.
pub(crate) fn take_later() -> Vec<GpuSet> {
    LATER.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default()
}

/// One kind of slot (textures, meshes or materials): the generation of every slot and whether it is released now.
#[derive(Default)]
pub(crate) struct Slots {
    gen_: Vec<u32>,
    released: Vec<bool>,
}

impl Slots {
    /// Slot `i` was handed out (new or recycled): a new generation, live. Returns the generation.
    pub(crate) fn handed(&mut self, i: u32) -> u32 {
        let i = i as usize;
        if self.gen_.len() <= i {
            self.gen_.resize(i + 1, 0);
            self.released.resize(i + 1, false);
        }
        self.gen_[i] = self.gen_[i].wrapping_add(1);
        self.released[i] = false;
        self.gen_[i]
    }

    /// Slot `i` is released by whatever path: the generation moves on, so no set entry made before acts on it again. `false` when
    /// it was already released (or never handed out).
    pub(crate) fn release(&mut self, i: u32) -> bool {
        let i = i as usize;
        if i >= self.gen_.len() || self.released[i] {
            return false;
        }
        self.gen_[i] = self.gen_[i].wrapping_add(1);
        self.released[i] = true;
        true
    }

    /// Whether the entry `(i, generation)` still names the live resource it was made for.
    pub(crate) fn current(&self, i: u32, g: u32) -> bool {
        self.gen_.get(i as usize).is_some_and(|&c| c == g) && !self.released[i as usize]
    }

    /// Slot `i`'s generation now (0 for a slot never handed out).
    pub(crate) fn generation(&self, i: u32) -> u32 {
        self.gen_.get(i as usize).copied().unwrap_or(0)
    }

    /// Whether slot `i` is released now (TEST GLUE `NFS_RES_CHECK`).
    pub(crate) fn is_released(&self, i: u32) -> bool {
        self.released.get(i as usize).copied().unwrap_or(false)
    }
}

/// One open capture: a set being filled, or a barrier that keeps the captures beneath it out of what is made above it, or an upload
/// memo (ISS36-VRAM-REUSE, [`UploadMemo`]): a barrier that also writes down (and, on a later pass, answers) the uploads made in it.
pub(crate) enum Capture {
    Set(GpuSet),
    Barrier,
    Memo(Box<MemoState>),
}

/// ISS36-VRAM-REUSE: which upload an entry of an [`UploadMemo`] answers (the variants of the texture uploads apart: the same pixels
/// uploaded with a generated chain are another texture).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum MemoKind {
    /// a texture upload: the tag names the call (plain levels, generated chain, a batch with chains, BC7, glyph atlas)
    Texture(u8),
    Mesh,
    DynamicMesh,
    Material,
}

impl MemoKind {
    pub(crate) fn kind(self) -> Kind {
        match self {
            MemoKind::Texture(_) => Kind::Texture,
            MemoKind::Mesh | MemoKind::DynamicMesh => Kind::Mesh,
            MemoKind::Material => Kind::Material,
        }
    }
}

/// One upload call written down: its kind, the hash of everything it was given, and the slots (with their generations) it handed out.
#[derive(Clone, Debug)]
pub(crate) struct MemoEntry {
    pub(crate) kind: MemoKind,
    pub(crate) hash: u128,
    pub(crate) ids: Vec<(u32, u32)>,
}

/// ISS36-VRAM-REUSE (port-side resource management, not the original's code): what one stretch of loading uploaded, by the hash of
/// its inputs, so a later pass of the same load can be answered with the same resources instead of uploading them again. The race's
/// track and sky are loaded under a memo ([`crate::Renderer::memo_begin`]); the race's replay pass (a pass of the session loop that
/// loads the race again, the original's 0x4B6EFB) loads them again under the first pass's memo: every upload whose inputs hash the same
/// and whose resource is still the one it made (not released, never written since: `update_texture`, a vertex write) gets the same id
/// back, so what the pass draws is what a fresh upload of the same bytes would show. The memo owns its resources: it is given back
/// whole ([`Self::into_set`]) when the race is left for good.
#[derive(Default, Debug)]
pub struct UploadMemo {
    pub(crate) entries: Vec<MemoEntry>,
    /// the uploads the last pass took from the memo before it, and those it made afresh (the logs, the probe)
    pub(crate) reused: usize,
    pub(crate) fresh: usize,
}

impl UploadMemo {
    /// Nothing written down.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The upload calls of the last pass answered from the memo before it, and those made afresh.
    pub fn reuse_counts(&self) -> (usize, usize) {
        (self.reused, self.fresh)
    }

    /// The memo's resources as a set, to give back ([`crate::Renderer::release_set`]).
    pub fn into_set(self) -> GpuSet {
        let mut set = GpuSet::default();
        for e in self.entries {
            let list = match e.kind.kind() {
                Kind::Texture => &mut set.textures,
                Kind::Mesh => &mut set.meshes,
                Kind::Material => &mut set.materials,
            };
            list.extend(e.ids);
        }
        set
    }
}

/// An open memo: the previous pass's entries (to answer from), which of them were taken, and the entries of this pass.
#[derive(Default)]
pub(crate) struct MemoState {
    pub(crate) prev: Vec<MemoEntry>,
    pub(crate) taken: Vec<bool>,
    pub(crate) by_key: std::collections::HashMap<(MemoKind, u128), Vec<usize>>,
    pub(crate) out: UploadMemo,
}

impl MemoState {
    pub(crate) fn new(prev: UploadMemo) -> Self {
        let mut by_key: std::collections::HashMap<(MemoKind, u128), Vec<usize>> = std::collections::HashMap::new();
        for (k, e) in prev.entries.iter().enumerate() {
            by_key.entry((e.kind, e.hash)).or_default().push(k);
        }
        Self { taken: vec![false; prev.entries.len()], prev: prev.entries, by_key, out: UploadMemo::default() }
    }

    /// The first entry of the previous pass not taken yet with this kind and hash and `valid` slots; taken, and written down again.
    pub(crate) fn take(&mut self, kind: MemoKind, hash: u128, valid: impl Fn(&MemoEntry) -> bool) -> Option<Vec<u32>> {
        let ks = self.by_key.get(&(kind, hash))?;
        let k = ks.iter().copied().find(|&k| !self.taken[k] && valid(&self.prev[k]))?;
        self.taken[k] = true;
        // (moved, not copied: `finish` gives back only the entries nothing took)
        let e = std::mem::replace(&mut self.prev[k], MemoEntry { kind, hash, ids: Vec::new() });
        let ids = e.ids.iter().map(|&(i, _)| i).collect();
        self.out.entries.push(e);
        self.out.reused += 1;
        Some(ids)
    }

    /// An upload made afresh in the memo.
    pub(crate) fn put(&mut self, kind: MemoKind, hash: u128, ids: Vec<(u32, u32)>) {
        self.out.entries.push(MemoEntry { kind, hash, ids });
        self.out.fresh += 1;
    }

    /// The memo closed: this pass's memo, and the previous pass's resources nothing took (to give back).
    pub(crate) fn finish(self) -> (UploadMemo, GpuSet) {
        let left = UploadMemo { entries: self.prev.into_iter().zip(self.taken).filter(|(_, t)| !t).map(|(e, _)| e).collect(), reused: 0, fresh: 0 };
        (self.out, left.into_set())
    }
}

/// ISS36-VRAM-REUSE: a 128-bit hash of an upload's inputs (two 64-bit lanes over 16-byte blocks, then mixed). Not a cryptographic
/// hash: two different inputs of one load agreeing on all 128 bits is not a case to plan for.
#[derive(Clone, Copy)]
pub(crate) struct InputHash {
    a: u64,
    b: u64,
    n: u64,
}

impl InputHash {
    const K1: u64 = 0x9E37_79B9_7F4A_7C15;
    const K2: u64 = 0xC2B2_AE3D_27D4_EB4F;

    pub(crate) fn new(tag: u64) -> Self {
        Self { a: tag ^ Self::K1, b: tag.rotate_left(32) ^ Self::K2, n: 0 }
    }

    #[inline]
    pub(crate) fn u64(&mut self, x: u64) {
        self.a = (self.a ^ x).wrapping_mul(Self::K1).rotate_left(31);
        self.b = (self.b.wrapping_add(x)).wrapping_mul(Self::K2).rotate_left(27);
        self.n = self.n.wrapping_add(1);
    }

    /// `d`'s bytes and length.
    pub(crate) fn bytes(&mut self, d: &[u8]) {
        // the aligned middle as whole words, four at a time into the two lanes (~1.2 GB/s in a debug build, where the per-step calls
        // dominate), the bytes before and after it one at a time. The same bytes at another alignment hash differently: a memo then
        // only misses (an upload made afresh), it never answers wrongly; heap buffers are 16-byte aligned on every target anyway.
        let (pre, mid, post) = bytemuck::pod_align_to::<u8, u64>(d);
        for &b in pre {
            self.u64(b as u64);
        }
        let (mut a, mut b) = (self.a, self.b);
        let mut quads = mid.chunks_exact(4);
        for w in &mut quads {
            let &[w0, w1, w2, w3] = w else { unreachable!() };
            a = (a ^ w0).wrapping_mul(Self::K1).rotate_left(31);
            b = (b ^ w1).wrapping_mul(Self::K2).rotate_left(27);
            a = (a ^ w2).wrapping_mul(Self::K1).rotate_left(31);
            b = (b ^ w3).wrapping_mul(Self::K2).rotate_left(27);
        }
        (self.a, self.b) = (a, b);
        for &w in quads.remainder() {
            self.u64(w);
        }
        for &b in post {
            self.u64(b as u64);
        }
        self.u64(d.len() as u64);
    }

    pub(crate) fn finish(self) -> u128 {
        let mix = |mut z: u64| {
            z = (z ^ (z >> 33)).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
            z = (z ^ (z >> 33)).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
            z ^ (z >> 33)
        };
        let (a, b) = (mix(self.a ^ self.n), mix(self.b.wrapping_add(self.a)));
        ((a as u128) << 64) | b as u128
    }
}

/// Which list of a [`GpuSet`] an id goes to.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Texture,
    Mesh,
    Material,
}

/// Write `(i, g)` into every open set down to the nearest barrier.
pub(crate) fn note(captures: &mut [Capture], kind: Kind, i: u32, g: u32) {
    for c in captures.iter_mut().rev() {
        match c {
            Capture::Barrier | Capture::Memo(_) => break,
            Capture::Set(s) => match kind {
                Kind::Texture => s.textures.push((i, g)),
                Kind::Mesh => s.meshes.push((i, g)),
                Kind::Material => s.materials.push((i, g)),
            },
        }
    }
}

/// TEST GLUE (`NFS_RES_CHECK=1`, not the original's): released slots are never handed out again and every frame's scene is checked
/// for a draw of a released mesh, material or texture (a warning per slot), so an owner that let go of something still drawn shows up.
pub(crate) fn check_mode() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NFS_RES_CHECK").is_some_and(|v| v != "0"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_entry_does_not_act_on_a_recycled_slot() {
        let mut s = Slots::default();
        let g1 = s.handed(3);
        assert!(s.current(3, g1));
        assert!(s.release(3));
        assert!(!s.release(3), "a second release does nothing");
        assert!(!s.current(3, g1));
        let g2 = s.handed(3);
        assert!(s.current(3, g2));
        assert!(!s.current(3, g1), "the old owner's entry is stale");
    }

    #[test]
    fn a_barrier_keeps_the_outer_capture_out() {
        let mut caps = vec![Capture::Set(GpuSet::default()), Capture::Barrier, Capture::Set(GpuSet::default())];
        note(&mut caps, Kind::Texture, 1, 1);
        let Capture::Set(outer) = &caps[0] else { unreachable!() };
        let Capture::Set(inner) = &caps[2] else { unreachable!() };
        assert!(outer.is_empty());
        assert_eq!(inner.counts(), (1, 0, 0));
        let mut caps = vec![Capture::Set(GpuSet::default()), Capture::Set(GpuSet::default())];
        note(&mut caps, Kind::Mesh, 2, 1);
        assert!(caps.iter().all(|c| matches!(c, Capture::Set(s) if s.counts() == (0, 1, 0))), "nested sets both record");
    }

    #[test]
    fn a_memo_answers_an_equal_upload_once_and_gives_back_the_rest() {
        let mut h = InputHash::new(1);
        h.bytes(&[1, 2, 3]);
        let one = h.finish();
        let mut h = InputHash::new(1);
        h.bytes(&[1, 2, 4]);
        let other = h.finish();
        assert_ne!(one, other);
        let mut first = MemoState::new(UploadMemo::default());
        first.put(MemoKind::Mesh, one, vec![(5, 1)]);
        first.put(MemoKind::Mesh, one, vec![(6, 1)]);
        first.put(MemoKind::Texture(0), one, vec![(7, 1)]);
        let (memo, left) = first.finish();
        assert!(left.is_empty());
        let mut second = MemoState::new(memo);
        assert_eq!(second.take(MemoKind::Mesh, one, |_| true), Some(vec![5]));
        assert_eq!(second.take(MemoKind::Mesh, other, |_| true), None, "other inputs");
        assert_eq!(second.take(MemoKind::Texture(1), one, |_| true), None, "another kind of upload");
        assert_eq!(second.take(MemoKind::Mesh, one, |e| e.ids[0].0 != 6), None, "a slot no longer valid is not taken");
        let (memo, left) = second.finish();
        assert_eq!(memo.reuse_counts(), (1, 0));
        assert_eq!(left.counts(), (1, 1, 0), "the mesh and the texture nothing took go back");
        assert_eq!(memo.into_set().counts(), (0, 1, 0));
    }

    #[test]
    fn the_input_hash_sees_every_byte_and_the_length() {
        let base: Vec<u8> = (0..100u8).collect();
        let h = |d: &[u8]| {
            let mut x = InputHash::new(0);
            x.bytes(d);
            x.finish()
        };
        let a = h(&base);
        for i in 0..base.len() {
            let mut d = base.clone();
            d[i] ^= 1;
            assert_ne!(h(&d), a, "byte {i}");
        }
        let mut longer = base.clone();
        longer.push(0);
        assert_ne!(h(&longer), a);
    }
}
