//! The HD texture export (ENHANCEMENT E41): the 3D world's textures as RGBA8 PNGs named by the key the game's loader computes
//! ([`super`]), plus `manifest.tsv`, for an upscaler. Used by `asset-extractor hd-export` and the game's own `--export-textures`.
//!
//! Output: `<outdir>/<key>.png` (key = `track/<track>/<entry>`, `car/<model>/f<N>/<entry>`, `carglobal/<file>/<entry>`,
//! `car/<model>/damage_<d|l>/<entry>`; see [`super`]) and `<outdir>/manifest.tsv`:
//!
//! `key class container entry w h format alpha wrap hd note`
//!
//! * `class`: `track`, `car`, `car-damage`, `sky`, `sky_detail` (exported, `hd=yes`); `sky` / `env` / `sprite` / `car-env` with `hd=no`
//!   (listed, no PNG: the textures whose pixel size or sampling is not a surface UV, or that the game reads on the CPU; the
//!   reason is in `note`). `sky_detail` is the horizon mountain strip (`horz`, `hor0`..: real detail, the upscaler's PBRify
//!   model), `sky` with `hd=yes` the cloud layers (flat gradients: bicubic).
//! * `alpha`: `none` (all opaque), `1bit` (0 / 255), `levels:N` (N distinct values), `smooth`; a tinted car entry says `slot`.
//! * `wrap`: the address modes of the materials that sample it (`wrap/wrap` = tiles, `clamp/clamp`, `mixed:...`, `unused`);
//!   `-` for the cars' pages (the entries are blitted into a page).
//!
//! The upscaled image must be exactly `scale x` the size in the manifest (default 4, `pack.txt` `scale=N` in the pack folder).
//! The game takes the colour from the pack and re-applies the original's alpha semantics itself (`hdpack::AlphaPolicy`).
//!
//! A track or car whose files do not read (an add-on's broken `.crp` or damage pack) is a warning and skipped (`go_on`);
//! only a failure to write the export ends it.

use crate::hdpack::{self, class, AlphaClass, ManifestRow};
use crate::{car::CarAssets, track::TrackAssets, GamePaths};
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

type Row = ManifestRow;

/// What to export.
#[derive(Debug, Clone, Default)]
pub struct ExportOptions {
    /// the tracks by file name (`alps`)
    pub tracks: Vec<String>,
    /// the car models by folder name (`993`)
    pub cars: Vec<String>,
    /// every track and car of the install, plus the listed-only packs
    pub all: bool,
    /// write the PNGs (else the manifest only)
    pub png: bool,
    /// only the rows of these classes
    pub only: Option<Vec<String>>,
}

/// One line of the export's progress: a track's or a car's count, or a warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    Info,
    Warning,
}

/// What an export wrote.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExportSummary {
    pub pngs: usize,
    pub rows: usize,
    pub hd_rows: usize,
}

struct Export<'a> {
    say: &'a mut dyn FnMut(Note, &str),
    out: PathBuf,
    png: bool,
    rows: Vec<Row>,
    /// key -> (container, entry): a collision of two sources on one key is an error
    seen: HashMap<String, (String, String)>,
    pngs: usize,
    /// `--only <class>[,<class>]`: only rows of these classes are kept (and written)
    only: Option<Vec<String>>,
}

impl Export<'_> {
    /// `<out>/<key>.png` of the row's pixels.
    fn write_png(out: &Path, row: &Row, px: &[u8]) -> Result<()> {
        hdpack::write_rgba_png(&out.join(format!("{}.png", row.key)), row.w, row.h, px).map_err(anyhow::Error::msg).context(OutputFailed)
    }

    fn add(&mut self, row: Row, rgba: Option<&[u8]>) -> Result<()> {
        if self.only.as_ref().is_some_and(|o| !o.contains(&row.class)) {
            return Ok(());
        }
        if let Some((c, e)) = self.seen.get(&row.key) {
            if *c != row.container || *e != row.entry {
                // two HD rows on one key would make the pack ambiguous: an error. Rows that are only listed (sprites and the like,
                // never in the pack: `common.fsh` has both `spik` and `SPIK`) are disambiguated with a suffix and a warning
                let other_hd = self.rows.iter().find(|r| r.key == row.key).is_some_and(|r| r.hd);
                if row.hd || other_hd {
                    bail!("key collision: {} is both {c}/{e} and {}/{}", row.key, row.container, row.entry);
                }
                (self.say)(Note::Warning, &format!("key collision of listed-only rows: {} is both {c}/{e} and {}/{}: the second is listed as {}.dup (never part of the pack)", row.key, row.container, row.entry, row.key));
                let mut row = row;
                row.key = format!("{}.dup", row.key);
                row.note = format!("{}; same key as {c}/{e} up to case", row.note);
                self.seen.insert(row.key.clone(), (row.container.clone(), row.entry.clone()));
                self.rows.push(row);
                return Ok(());
            }
            // the same entry name twice in one container (or a shared pack met again): the loader keeps the LAST
            // image under a name (`tex_ids.insert`), so does the export — the manifest row is replaced
            if let Some(old) = self.rows.iter_mut().find(|r| r.key == row.key) {
                if (old.w, old.h) != (row.w, row.h) {
                    let msg = format!("{} appears twice with different sizes ({}x{} then {}x{}): the last wins in the pack; the game applies the pack image only to the entry it fits (the other keeps the original)", row.key, old.w, old.h, row.w, row.h);
                    (self.say)(Note::Warning, &msg);
                }
                *old = row;
                if let (true, true, Some(px)) = (self.png, old.hd, rgba) {
                    Self::write_png(&self.out, old, px)?;
                }
                return Ok(());
            }
        }
        self.seen.insert(row.key.clone(), (row.container.clone(), row.entry.clone()));
        if let (true, true, Some(px)) = (self.png, row.hd, rgba) {
            Self::write_png(&self.out, &row, px)?;
            self.pngs += 1;
        }
        self.rows.push(row);
        Ok(())
    }
}

fn alpha_kind(rgba: &[u8], tinted: bool) -> String {
    AlphaClass::of(rgba, tinted).to_manifest()
}

fn mode(a: u32) -> &'static str {
    match a {
        0 => "clamp",
        1 => "wrap",
        2 => "mirror",
        _ => "?",
    }
}

fn fmt_name(code: u8) -> String {
    match nfs_formats::fsh::PixelFormat::from_code(code & 0x7F) {
        Some(f) => format!("{f:?}"),
        None => format!("0x{:02X}", code & 0x7F),
    }
}

/// Write the textures `opts` names under `out` as `<key>.png` with `manifest.tsv`; `say` gets each track's and car's line and
/// every warning.
pub fn export(paths: &GamePaths, out: &Path, opts: &ExportOptions, say: &mut dyn FnMut(Note, &str)) -> Result<ExportSummary> {
    let (mut tracks, mut cars) = (opts.tracks.iter().map(|t| t.to_lowercase()).collect::<Vec<_>>(), opts.cars.clone());
    if opts.all {
        tracks = list_stems(&paths.track_dir(), "crp");
        cars = list_stems(&paths.car_model_dir(), "crp");
    }
    if tracks.is_empty() && cars.is_empty() {
        bail!("nothing to export: no track or car given");
    }
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let mut ex = Export { say, out: out.to_path_buf(), png: opts.png, rows: Vec::new(), seen: HashMap::new(), pngs: 0, only: opts.only.clone() };
    for t in &tracks {
        let r = export_track(paths, t, &mut ex);
        go_on(&mut ex, "track", t, r)?;
    }
    // `only` without a car class: the cars are not walked at all
    let cars_wanted = ex.only.as_ref().is_none_or(|o| o.iter().any(|c| c.starts_with("car")));
    for c in cars.iter().filter(|_| cars_wanted) {
        let r = export_car(paths, c, &mut ex);
        go_on(&mut ex, "car", c, r)?;
    }
    if opts.all {
        export_listed_only(paths, &mut ex)?;
    }
    std::fs::write(out.join("manifest.tsv"), hdpack::write_manifest(&ex.rows))?;
    Ok(ExportSummary { pngs: ex.pngs, rows: ex.rows.len(), hd_rows: ex.rows.iter().filter(|r| r.hd).count() })
}

/// A PNG of the export could not be written (the output folder, the disk): the export ends, unlike a game file it cannot read.
#[derive(Debug)]
struct OutputFailed;

impl std::fmt::Display for OutputFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("writing the export failed")
    }
}

/// One track's or car's export ended in an error. A file of the install that does not read (a broken mod `.crp`, a damaged
/// `<model>L.fsh`, a key collision of its entries) is a warning and the export goes on with the next one: one bad add-on
/// does not cost the player the whole export. The rows written before the error stay (their PNGs are on disk). A failure to
/// write the export itself still ends it.
fn go_on(ex: &mut Export<'_>, what: &str, name: &str, r: Result<()>) -> Result<()> {
    match r {
        Err(e) if e.downcast_ref::<OutputFailed>().is_some() => Err(e.context(format!("{what} {name}"))),
        Err(e) => {
            (ex.say)(Note::Warning, &format!("{what} {name}: not exported in full, the export goes on ({e:#})"));
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

/// The file stems of `dir`'s `*.<ext>` files (case-insensitive), sorted, lower-case.
fn list_stems(dir: &Path, ext: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(ext)))
        .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().to_string()))
        .collect();
    v.sort();
    v.dedup_by_key(|s| s.to_lowercase());
    v
}

fn export_track(paths: &GamePaths, name: &str, ex: &mut Export<'_>) -> Result<()> {
    let t = TrackAssets::load(paths, name)?;
    let mats = t.materials()?;
    let projectors: std::collections::HashSet<String> = crate::track_lights::track_projectors(&t).iter().map(|p| hdpack::safe(&p.texture)).collect();
    let mut n = 0;
    for tex in &t.textures {
        // the address modes of every material that samples it
        let mut modes: Vec<String> = mats.iter().filter(|m| m.texture_name() == tex.name).map(|m| format!("{}/{}", mode(m.address[0]), mode(m.address[1]))).collect();
        modes.sort();
        modes.dedup();
        let wrap = match modes.len() {
            0 => "unused".to_string(),
            1 => modes[0].clone(),
            _ => format!("mixed:{}", modes.join("|")),
        };
        let excluded = projectors.contains(&hdpack::safe(&tex.name));
        let rgba = &tex.mips[0];
        ex.add(
            Row {
                key: hdpack::key_track(name, &tex.name),
                class: if excluded { class::SPRITE } else { class::TRACK }.into(),
                container: format!("Track/{name}.fsh"),
                entry: tex.name.trim().to_string(),
                w: tex.width,
                h: tex.height,
                format: fmt_name(tex.code),
                alpha: alpha_kind(rgba, false),
                wrap,
                hd: !excluded,
                note: if excluded { "excluded: the car-shadow projector's map (projective sampling, not a surface UV)".into() } else { String::new() },
            },
            Some(rgba),
        )?;
        n += 1;
    }
    // listed only: the track's `.env` (reflection / sky maps, a sphere-mapped lookup, not a surface texture)
    for tex in &t.env_textures {
        ex.add(
            Row { key: hdpack::key_env(name, &tex.name), class: class::ENV.into(), container: format!("Track/{name}.env"), entry: tex.name.trim().to_string(), w: tex.width, h: tex.height, format: fmt_name(tex.code), alpha: alpha_kind(&tex.mips[0], false), wrap: "-".into(), hd: false, note: "excluded: reflection / sky-map lookups (spherical UV, 3D-world but low-detail by design)".into() },
            None,
        )?;
    }
    // the track's sky pack (`Track/Sky/<track>.fsh`, `sky.rs`): the horizon mountain strip and the cloud layers are GPU textures
    // sampled by NORMALIZED UVs (the ring's tile fractions `segment_uv`, the cloud grid's `j / a`, `i / b`), so their size does not
    // matter and they take the pack; every other entry is a colour map the game reads on the CPU (16 x 16 sky maps = the layers'
    // vertex colours, `hzcl` = the ring's 16 x 2 tint strip, `ltmp` = the lightning's colours)
    let sky_file = nfs_formats::sky::SkyFile::parse(&t.sky_params.join("\n")).ok();
    let mut clouds: std::collections::HashSet<String> = std::collections::HashSet::new();
    for b in sky_file.iter().flat_map(|f| &f.blocks) {
        clouds.extend(b.clouds.iter().flatten().map(|c| c.trim().to_lowercase()));
        clouds.extend(b.regions.iter().filter_map(|r| r.cloud.as_ref()).map(|c| c.trim().to_lowercase()));
    }
    for tex in &t.sky_textures {
        let n = tex.name.trim().to_lowercase();
        let horizon = n == "horz" || (n.len() == 4 && n.starts_with("hor") && n.as_bytes()[3].is_ascii_digit());
        let cloud = clouds.contains(&n) && n != "none" && !n.starts_with("flat");
        let (class, hd, note) = if horizon {
            (class::SKY_DETAIL, true, "the horizon mountain strip: normalized tile UVs, real detail".to_string())
        } else if cloud {
            (class::SKY, true, "a cloud layer: normalized, repeating UVs; a flat gradient (bicubic is enough)".to_string())
        } else {
            (class::SKY, false, "excluded: a colour map the game reads on the CPU (the layers' vertex colours / the ring's tint / the lightning's)".to_string())
        };
        ex.add(
            Row { key: hdpack::key_sky(name, &tex.name), class: class.into(), container: format!("Track/Sky/{name}.fsh"), entry: tex.name.trim().to_string(), w: tex.width, h: tex.height, format: fmt_name(tex.code), alpha: alpha_kind(&tex.mips[0], false), wrap: if hd { "wrap/wrap".into() } else { "-".into() }, hd, note },
            Some(&tex.mips[0]),
        )?;
    }
    (ex.say)(Note::Info, &format!("track {name}: {n} textures"));
    Ok(())
}

fn export_car(paths: &GamePaths, model: &str, ex: &mut Export<'_>) -> Result<()> {
    let car = match CarAssets::load(paths, model) {
        Ok(c) => c,
        Err(e) => {
            (ex.say)(Note::Warning, &format!("car {model}: skipped ({e})"));
            return Ok(());
        }
    };
    let mut n = 0;
    for e in car.car_entries(paths)? {
        let mut note = String::new();
        if e.tinted {
            note.push_str("paint-slot alpha: the game re-applies the original's alpha values; upscale the colour, never trust the alpha; ");
        }
        if e.has_text {
            note.push_str("excluded: carries page text (plate / race number, drawn at the original size)");
        }
        if e.page_bpp == 565 && e.tinted && e.format == "Indexed8" {
            note.push_str("excluded: tinted palette entry on a 565 page (the original writes nothing)");
        }
        let hd = e.hd_eligible;
        ex.add(Row { key: e.key.clone(), class: class::CAR.into(), container: e.container.clone(), entry: e.entry.clone(), w: e.width, h: e.height, format: e.format.clone(), alpha: alpha_kind(&e.rgba, e.tinted), wrap: "-".into(), hd, note: note.trim_end_matches("; ").to_string() }, Some(&e.rgba))?;
        n += 1;
    }
    // the damage decals of `<model>D.fsh` (dark paint) and `<model>L.fsh` (light paint)
    for light in [false, true] {
        for p in crate::car::damage_patches(paths, model, light)? {
            let img = &p.image;
            ex.add(
                Row {
                    key: hdpack::key_car_damage(model, light, p.index, &img.name),
                    class: class::CAR_DAMAGE.into(),
                    container: format!("CarModel/{model}{}.fsh", if light { "L" } else { "D" }),
                    entry: img.name.trim().to_string(),
                    w: img.width,
                    h: img.height,
                    format: fmt_name(img.code),
                    alpha: alpha_kind(&img.mips[0], false),
                    wrap: "-".into(),
                    hd: true,
                    note: format!("blended onto page {} at ({}, {}) by damage level", p.page + 1, p.x, p.y),
                },
                Some(&img.mips[0]),
            )?;
            n += 1;
        }
    }
    (ex.say)(Note::Info, &format!("car {model}: {n} textures"));
    Ok(())
}

/// `--all`: the 3D-world packs that are not part of the pack (listed in the manifest only, with the reason).
fn export_listed_only(paths: &GamePaths, ex: &mut Export<'_>) -> Result<()> {
    for (dir, file, class, why) in [
        (paths.render_dir(), "common.fsh", class::SPRITE, "particles, flares, sun, splashes, skid dust: sprite sheets addressed in texel / atlas units, drawn as screen / billboard sprites"),
        (paths.render_dir(), "particle.fsh", class::SPRITE, "particle atlas: sub-rectangles in texels (particle.ini)"),
        (paths.car_model_dir(), "carcmn.fsh", class::CAR_ENV, "the cars' shared environment / specular maps (spherical lookups, low-detail by design)"),
    ] {
        let Some(p) = GamePaths::find_file(&dir, file) else { continue };
        let Ok(raw) = std::fs::read(&p) else { continue };
        let Ok(data) = nfs_formats::refpack::maybe_decompress(&raw) else { continue };
        let Ok(pack) = crate::texture::decode_pack(&p, &data) else { continue };
        let stem = file.trim_end_matches(".fsh");
        let folder = dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        for tex in pack {
            ex.add(
                Row { key: hdpack::key_listed(class, stem, &tex.name), class: class.into(), container: format!("{folder}/{file}"), entry: tex.name.trim().to_string(), w: tex.width, h: tex.height, format: fmt_name(tex.code), alpha: alpha_kind(&tex.mips[0], false), wrap: "-".into(), hd: false, note: format!("excluded: {why}") },
                None,
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(root: &Path, out: &Path, opts: &ExportOptions) -> (Result<ExportSummary>, Vec<String>) {
        let mut warnings = Vec::new();
        let r = export(&GamePaths { root: root.to_path_buf() }, out, opts, &mut |n, l| {
            if n == Note::Warning {
                warnings.push(l.to_string());
            }
        });
        (r, warnings)
    }

    /// An unreadable track `.crp` in `GameData/Track` (an add-on's broken file) is a warning, not the end of the export: the
    /// manifest is still written.
    #[test]
    fn a_broken_track_does_not_end_the_export() {
        let dir = std::env::temp_dir().join(format!("nfs_hdexport_track_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("root");
        std::fs::create_dir_all(root.join("GameData/Track")).unwrap();
        std::fs::create_dir_all(root.join("GameData/CarModel")).unwrap();
        std::fs::write(root.join("GameData/Track/junk.crp"), (0..4000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect::<Vec<u8>>()).unwrap();
        let (r, w) = run(&root, &dir.join("out"), &ExportOptions { all: true, png: true, ..Default::default() });
        assert!(r.is_ok(), "{r:?}");
        assert!(w.iter().any(|l| l.starts_with("track junk: not exported in full")), "{w:?}");
        assert!(dir.join("out/manifest.tsv").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A car whose `.crp` reads but whose damage pack `<model>L.fsh` does not (the error used to end the whole export after the
    /// car's pages) is skipped with a warning, and the export goes on to the next car; a broken track beside it does not stop
    /// it either. The car after it is the stock 993, exported in full.
    #[test]
    fn one_bad_car_does_not_end_the_export() {
        let game = nfs_devdata::need_game!();
        let paths = GamePaths { root: game };
        let dir = std::env::temp_dir().join(format!("nfs_hdexport_car_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("root");
        let cars = root.join("GameData/CarModel");
        std::fs::create_dir_all(&cars).unwrap();
        std::fs::create_dir_all(root.join("GameData/Track")).unwrap();
        // copies of the 993's files and the shared packs (the install itself is only read)
        for e in std::fs::read_dir(paths.car_model_dir()).unwrap().flatten() {
            let n = e.file_name().to_string_lossy().to_lowercase();
            let shared = n.ends_with(".fsh") && !n.starts_with(|c: char| c.is_ascii_digit());
            if n.starts_with("993") || shared {
                std::fs::copy(e.path(), cars.join(e.file_name())).unwrap();
            }
        }
        let file = |suffix: &str| GamePaths::find_file(&paths.car_model_dir(), &format!("993{suffix}")).unwrap();
        // the add-on sorts first ("000bad" < "993"), so the old code ended before the stock car
        std::fs::copy(file(".crp"), cars.join("000bad.crp")).unwrap();
        std::fs::copy(file(".tpg"), cars.join("000bad.tpg")).unwrap();
        std::fs::write(cars.join("000badL.fsh"), b"SHPI not really").unwrap();
        std::fs::write(root.join("GameData/Track/junk.crp"), [0x55u8; 600]).unwrap();
        let (r, w) = run(&root, &dir.join("out"), &ExportOptions { all: true, png: false, ..Default::default() });
        let s = r.expect("the export goes on");
        assert!(w.iter().any(|l| l.starts_with("car 000bad: not exported in full")), "{w:?}");
        assert!(w.iter().any(|l| l.starts_with("track junk: not exported in full")), "{w:?}");
        let manifest = std::fs::read_to_string(dir.join("out/manifest.tsv")).unwrap();
        assert!(manifest.lines().any(|l| l.starts_with("car/993/damage_")), "the stock car after the bad one is exported in full");
        assert!(s.hd_rows > 100);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A PNG that cannot be written (a file stands where the export's `car` folder goes) still ends the export.
    #[test]
    fn a_failed_write_ends_the_export() {
        let game = nfs_devdata::need_game!();
        let dir = std::env::temp_dir().join(format!("nfs_hdexport_out_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("out")).unwrap();
        std::fs::write(dir.join("out/car"), b"x").unwrap();
        let (r, _) = run(&game, &dir.join("out"), &ExportOptions { cars: vec!["993".into()], png: true, ..Default::default() });
        assert!(r.is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
