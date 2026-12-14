//! TEST GLUE: a COPY of a profile `.sav` with one more garage car —
//! `mk_owned_car <in.sav> <out.sav> <car id> <paint set> <package> [stripe1 row] [stripe2 row]`.
//! For checking how the front end and a race paint a garage car with a non-zero stripe package.
use nfs_game::career::{CareerTables, OwnedCar, Trim};
use nfs_game::save::{career_from_sav, career_to_sav, Profile};

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (inp, out) = (&a[0], &a[1]);
    let (id, set, package): (u16, u8, u8) = (a[2].parse().unwrap(), a[3].parse().unwrap(), a[4].parse().unwrap());
    let s1: u8 = a.get(5).map_or(set, |v| v.parse().unwrap());
    let s2: u8 = a.get(6).map_or(set, |v| v.parse().unwrap());
    let paths = nfs_assets::GamePaths::locate().expect("game data");
    let t = CareerTables::load(&paths).expect("tables");
    let sav = nfs_formats::sav::SaveFile::parse(&std::fs::read(inp).unwrap()).unwrap();
    let mut c = career_from_sav(&sav, &t);
    let mut o = OwnedCar::construct(&t, id, set, 0);
    o.trim = Trim { interior: 0, stripe1: s1, stripe2: s2, package, decal: -1 };
    c.garage.insert(0, o);
    let stem = std::path::Path::new(out).file_stem().unwrap().to_string_lossy().to_string();
    let p = Profile::from_stem(&stem).unwrap_or_else(|| Profile::new("DRIVER", 8));
    std::fs::write(out, career_to_sav(&c, &t, &p).write()).unwrap();
    println!("garage now {} cars", c.garage.len());
}
