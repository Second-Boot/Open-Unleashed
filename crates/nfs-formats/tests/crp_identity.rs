//! Every shipped `.crp` parses to the same data as before the parser followed the original's
//! header walk (`RE/FORMATS.md` §4, `RE/notes/loaders.md` §2.3): a hash of everything the parser
//! hands out — the entry tables, the articles' part runs, materials, render methods, `BndP` / `Wndo`,
//! texture references and every article's geometry and damage zones — per file, against the table
//! taken with the old parser. Skipped without the game data.
//!
//! `NFS_CRP_HASH_PRINT=1 cargo test -p nfs-formats --test crp_identity -- --nocapture` prints the
//! table instead of checking it.
use nfs_devdata::{need_data_set, DataSet};
use nfs_formats::{
    crp::{ArticleGeometry, Crp},
    refpack,
};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// FNV-1a 64 over formatted text, without building the whole string.
struct Fnv(u64);

impl std::fmt::Write for Fnv {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        for b in s.bytes() {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(0x100_0000_01b3);
        }
        Ok(())
    }
}

fn crp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            crp_files(&p, out);
        } else if p.extension().and_then(|x| x.to_str()).is_some_and(|x| x.eq_ignore_ascii_case("crp")) {
            out.push(p);
        }
    }
}

/// The geometry as the table's parser printed it: it did not hand out the `$n` planes.
fn geometry_text<E: std::fmt::Debug>(mut g: Result<ArticleGeometry, E>) -> String {
    if let Ok(g) = &mut g {
        g.primitives.iter_mut().for_each(|p| p.planes.clear());
    }
    format!("{g:?}").replace(", planes: []", "")
}

fn hash_file(data: &[u8]) -> String {
    let mut h = Fnv(0xcbf2_9ce4_8422_2325);
    let c = match Crp::parse(data) {
        Ok(c) => c,
        Err(_) => return "ERR".into(),
    };
    let _ = write!(h, "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}", c.kind, c.header_a, c.header_b, c.header_c, c.level, c.material_entries);
    let _ = write!(h, "|{:?}", c.articles(data).map(|a| a.iter().map(|a| (a.level_index, a.parts.clone())).collect::<Vec<_>>()));
    let _ = write!(h, "|{:?}|{:?}", c.materials(data), c.render_methods(data));
    let _ = write!(h, "|{:?}|{:?}", c.bound_points(data), c.window_points(data));
    let _ = write!(h, "|{:?}|{:?}", c.texture_file_name(data), c.embedded_texture_files(data).map(|v| v.iter().map(|b| b.len()).collect::<Vec<_>>()));
    if let Ok(arts) = c.articles(data) {
        for a in &arts {
            let _ = write!(h, "|{}", geometry_text(c.article_geometry(data, a)));
            let _ = write!(h, "|{}", geometry_text(c.article_geometry_damage(data, a)));
        }
    }
    format!("{:016x}", h.0)
}

/// The repack's bonus cars: the four `.crp` the retail data does not ship (its catalogue names them all the same).
const REPACK_ONLY: [&str; 4] = ["GameData/CarModel/928.crp", "GameData/CarModel/959.crp", "GameData/CarModel/gt2.crp", "GameData/CarModel/gt3.crp"];

/// `(path under the game root, hash)` taken with the parser before the header walk, on the repack; the retail data has the
/// same files with the same hashes but [`REPACK_ONLY`].
const EXPECTED: &[(&str, &str)] = &[
    // not a model (unread by the game, `RE/notes/career.md` §8); the German 3.0 copy differs in its tail and is no model either
    ("FEData/Data/NFS5.CRP", "ERR"),
    ("FEData/Models/dealer2a.crp", "4323484842058e96"),
    ("FEData/Models/dealer2b.crp", "641bc29a13e18e3f"),
    ("FEData/Models/dealer2c.crp", "85cc1267327aeb29"),
    ("FEData/Models/factory.crp", "c5e7c79ec81ed44d"),
    ("FEData/Models/garage.crp", "803c5a91b1762609"),
    ("FEData/Models/track.crp", "3219042f76e02315"),
    ("FEData/Models/trackwall.crp", "d21cc7767fae085c"),
    ("FEData/Models/victory.crp", "b05f85e0da3c0c41"),
    ("GameData/CarModel/356_1.crp", "5b1430b47e579068"),
    ("GameData/CarModel/356a.crp", "54083a88ba1dc338"),
    ("GameData/CarModel/356b.crp", "060db506fc89006a"),
    ("GameData/CarModel/550.crp", "bb41de4d1e0d6b28"),
    ("GameData/CarModel/901.crp", "51a53147b485ae37"),
    ("GameData/CarModel/914.crp", "f92bac01d33c040d"),
    ("GameData/CarModel/928.crp", "e346000dd3f46967"),
    ("GameData/CarModel/930.crp", "990bb641c175006b"),
    ("GameData/CarModel/935.crp", "4225280742a06369"),
    ("GameData/CarModel/944.crp", "235408efd3143294"),
    ("GameData/CarModel/959.crp", "bf2ce450e9a9fbba"),
    ("GameData/CarModel/964.crp", "3f171b372d4974fe"),
    ("GameData/CarModel/993.crp", "946937365d578cd4"),
    ("GameData/CarModel/996.crp", "e5cc3fc132b2b864"),
    ("GameData/CarModel/boxster.crp", "54e0dc53e17658f7"),
    ("GameData/CarModel/cop356.crp", "79a549017d593ac6"),
    ("GameData/CarModel/cop356_german.crp", "1388a73f74f9e902"),
    ("GameData/CarModel/cop930.crp", "c815aba2496b4be2"),
    ("GameData/CarModel/cop930_german.crp", "abeaf6604311d1bc"),
    ("GameData/CarModel/cop993.crp", "b1833d7d125c0a58"),
    ("GameData/CarModel/cop993_german.crp", "da0342cf394493cb"),
    ("GameData/CarModel/eas1.crp", "dc380ad75caa8460"),
    ("GameData/CarModel/eas10.crp", "28334f6a5d8d8eb3"),
    ("GameData/CarModel/eas11.crp", "ca1bfda550dc4a52"),
    ("GameData/CarModel/eas2.crp", "8a7ccc33b68257e8"),
    ("GameData/CarModel/eas3.crp", "b93eb7fb569d936b"),
    ("GameData/CarModel/eas4.crp", "00ec36c92a10b94c"),
    ("GameData/CarModel/eas5.crp", "80e2c328e1368cb9"),
    ("GameData/CarModel/eas6.crp", "db2c5b2e54bc5ce4"),
    ("GameData/CarModel/eas7.crp", "241cabf18361765c"),
    ("GameData/CarModel/eas8.crp", "b1d866783942c6da"),
    ("GameData/CarModel/eas9.crp", "3509ec74c894acda"),
    ("GameData/CarModel/eden1.crp", "3961166c889c1e30"),
    ("GameData/CarModel/eden2.crp", "60358ca411a563de"),
    ("GameData/CarModel/eden3.crp", "b77a987c5694312b"),
    ("GameData/CarModel/eden4.crp", "dc36b5ca3d3778eb"),
    ("GameData/CarModel/eden5.crp", "f40cbd02f9f5e36c"),
    ("GameData/CarModel/f901.crp", "ec12b33c4f69fa07"),
    ("GameData/CarModel/f996.crp", "c2bbc32b45a0733c"),
    ("GameData/CarModel/fboxster.crp", "44244d4143f32c0a"),
    ("GameData/CarModel/gt1.crp", "4c84d8b57fbb8b77"),
    ("GameData/CarModel/gt2.crp", "946937365d578cd4"),
    ("GameData/CarModel/gt3.crp", "a64b4eb1950dcc55"),
    ("GameData/CarModel/postship.crp", "589564dc8f4061ee"),
    ("GameData/Track/alps.crp", "95d09a92ee7ff71d"),
    ("GameData/Track/autobahn.crp", "163644b97feb01b5"),
    ("GameData/Track/canyon.crp", "25e25cbf2fa37be9"),
    ("GameData/Track/castle.crp", "76621c3ad7972bd1"),
    ("GameData/Track/coastal.crp", "bef703ee7e7d8d52"),
    ("GameData/Track/farmland.crp", "1a5c90a6847e4c5a"),
    ("GameData/Track/foothills.crp", "77dc08be95f74565"),
    ("GameData/Track/forest.crp", "7843431de7dcccd0"),
    ("GameData/Track/industrial.crp", "e016cf28dcf05342"),
    ("GameData/Track/monaco1.crp", "5750461e8383c061"),
    ("GameData/Track/monaco2.crp", "4f27a19e14d035ca"),
    ("GameData/Track/monaco3.crp", "961dd8522e43471d"),
    ("GameData/Track/monaco4.crp", "7b87c3b1bf81da94"),
    ("GameData/Track/monaco5.crp", "3608d90a9de99a42"),
    ("GameData/Track/skidpad.crp", "83d6b856c8023560"),
];

#[test]
fn every_stock_crp_parses_as_before() {
    let (root, set) = need_data_set!();
    let mut files = Vec::new();
    crp_files(&root.join("GameData"), &mut files);
    crp_files(&root.join("FEData"), &mut files);
    files.sort();
    let mut got = Vec::new();
    for p in &files {
        let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let raw = std::fs::read(p).unwrap();
        let h = match refpack::maybe_decompress(&raw) {
            Ok(d) => hash_file(&d),
            Err(_) => "ERR".into(),
        };
        got.push((rel, h));
    }
    if std::env::var_os("NFS_CRP_HASH_PRINT").is_some() {
        for (p, h) in &got {
            println!("    ({p:?}, {h:?}),");
        }
        return;
    }
    let expected: Vec<&(&str, &str)> = EXPECTED.iter().filter(|(p, _)| set == DataSet::Repack || !REPACK_ONLY.contains(p)).collect();
    assert_eq!(got.len(), expected.len(), "number of .crp files");
    for ((p, h), (ep, eh)) in got.iter().zip(expected) {
        assert_eq!(p, ep);
        assert_eq!(h, eh, "{p}");
    }
}
