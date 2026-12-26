//! Native macOS application entry point.
//!
//! Timing model (CONFIRMED by disassembly, `RE/notes/timing.md`): the original runs a fixed-step
//! game tick at **64 Hz** (15.625 ms, `GameTick` = 0x414FF0), paced by a 128 Hz multimedia timer;
//! controller input is latched at 32 Hz. No delta-time scaling exists in the original.
//!
//! Current state (M5 in progress): loads a real track and a real car, places the car at the
//! forward start pose and runs the recovered vehicle model (`nfs-physics::vehicle`) from
//! keyboard/gamepad input, with a chase camera.
//!
//! ```text
//! porsche                                  # menu: choose track and car, Enter to race
//! porsche [track] [car] [sim] [--fe[=layout]] [--debug-menu] [--screenshot out.png] [--autotest N [--follow]] [--opponents N] [--record run.csv]
//!        [--net host[:PORT] | --net join:HOST[:PORT] [--net-name NAME]]
//! porsche --send | --send-to HOST[:PORT] --code NNNN | --receive DIR | --import FOLDER|ZIP|ISO DEST   # the game data to / from another device, no window
//! keys: arrows = steer/throttle/brake, space = handbrake, C = camera, R = reset to track, Esc = quit
//! ```

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

// Layout of the crate: `app` (the `App` state and its `impl App` blocks, one module per subsystem),
// `hud` (the race HUD), and the front-end / network modules below. Every module starts with
// `use crate::*;`, so the imports below and the items re-exported here are visible crate-wide.
mod accessors;
#[cfg(target_os = "android")]
mod android;
mod app;
mod brand;
mod career_ui;
mod cli;
mod diag;
mod guard;
mod hud;
mod hud_str;
mod hud_cfg;
mod intro_run;
mod loopctl;
mod netplay;
mod parts_shop;
mod perf_log;
mod power;
mod setup;
mod transfer_cli;
use app::*;
use hud::*;
use loopctl::LoopCtl;

use anyhow::Result;
use career_ui::{CareerOpponent, CareerUi};
use glam::{Mat4, Quat, Vec3};
use nfs_assets::{GamePaths, car::{CarAssets, Paint}, track::TrackAssets};
use nfs_game::layout::{CarRow, CarRowKind, ListCell, ListRow, TrackMapEvent};
use nfs_game::{
    lanes::{LaneCar, lane_of, lane_span},
    race::{RaceProgress, SliceTable, grid_pose_with_offset},
    racecar::{Controller, RaceCar},
    records::{Records, format_ticks, format_time_dword},
    skill::{SkillEvent, SkillTest},
    sky::Sky,
    text::BitmapFont,
    traffic::{Reference, TrafficSet, TrafficSpec},
    world::{CarModel, TrackWorld},
};
use nfs_input::{Action, InputState, gamepad::Gamepads};
use nfs_physics::{
    specs::CarSpecs,
    vehicle::{Controls, Vehicle},
};
use nfs_renderer::{Camera, Renderer, Scene, Sprite, TextureData, TextureId};
use std::sync::Arc;
use std::time::{Duration, Instant};
use nfs_window::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use nfs_window::window::{Window, WindowId};
use nfs_window::{ActiveEventLoop, ApplicationHandler, EventLoop, EventLoopOptions};

// (Android: the crate root is a shared library there, and `android::SDL_main` runs this)
fn main() {
    // PLATFORM GLUE iOS: UIKit's own main first (`SDL_RunApp`); the game starts from inside it, in `ios_main`
    #[cfg(target_os = "ios")]
    nfs_window::run_main(ios_main);
    #[cfg(not(target_os = "ios"))]
    {
        diag::init();
        let r = run();
        // a clean end (or a reported error) is not a crash for the start-up guard
        guard::end();
        if let Err(e) = r {
            diag::fatal(&e);
            std::process::exit(1);
        }
        if nfs_renderer::device_lost() {
            diag::gpu_lost();
            std::process::exit(1);
        }
    }
}

/// PLATFORM GLUE iOS: the game's start once UIKit runs. Its loop is then UIKit's (`EventLoop::spawn_app`): `run` returns at
/// once and so does this, and the process ends from the loop (the start-up guard's end after the `App` is dropped).
#[cfg(target_os = "ios")]
unsafe extern "C" fn ios_main(_argc: std::ffi::c_int, _argv: *mut *mut std::ffi::c_char) -> std::ffi::c_int {
    diag::init();
    let r = run();
    if let Err(e) = r {
        guard::end();
        diag::fatal(&e);
        std::process::exit(1);
    }
    // a run that ended before any loop (`--help`, a headless one)
    if !nfs_window::spawned() {
        guard::end();
        std::process::exit(0);
    }
    0
}

/// ENHANCEMENT E41: `--export-textures <dir>`: every track's and car's textures as RGBA PNGs named by their HD pack keys
/// (`nfs_assets::hdpack::export`, what `asset-extractor hd-export --all` writes), for a player to upscale x4 into `hd_textures/x4`.
/// The end is shown in a box (a release build on Windows has no console).
fn export_textures(out: &std::path::Path) -> Result<()> {
    let paths = GamePaths::locate()?;
    tracing::info!(root = %paths.root.display(), out = %out.display(), "HD texture export (ENHANCEMENT E41)");
    let opts = nfs_assets::hdpack::export::ExportOptions { all: true, png: true, ..Default::default() };
    let s = nfs_assets::hdpack::export::export(&paths, out, &opts, &mut |note, line| match note {
        nfs_assets::hdpack::export::Note::Info => tracing::info!("{line}"),
        nfs_assets::hdpack::export::Note::Warning => tracing::warn!("{line}"),
    })?;
    tracing::info!(pngs = s.pngs, rows = s.rows, "HD texture export done (ENHANCEMENT E41)");
    let out = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    diag::notice(&format!(
        "{} textures written to\n{}\n\nUpscale them 4x, keep the folders and the file names, and put the result in hd_textures/x4 beside the game.",
        s.pngs,
        out.display()
    ));
    Ok(())
}

/// The front end's catalogues at start-up (`FeCatalogues` before any profile): the kind-0 car lists in the original's order, the track lists on
/// the chronicle's first year, and the launch's laps / traffic / cops / direction — the block of `run` that built the menu, moved out whole.
#[allow(clippy::too_many_arguments)]
fn initial_menu(catalog: &[nfs_formats::fedata::CarCatalogEntry], model_dir: &std::path::Path, track_all: Vec<String>, track_looped: Vec<String>, num_laps: u32, fe: &nfs_formats::fetxt::RaceSettings, backwards: bool, records: &Records) -> FeCatalogues {
    // `GenericCar.Car`'s own list, `[0x6919EC]`, is rebuilt by `0x4F3E40` (kind-0 records only
    // — `record+0x1F4 == 0`, 0x4F400E…0x4F4087, `nfs-formats/src/fedata.rs`'s own `kind` field,
    // "only kind 0 may be listed or raced" — plus the `+0x204` dealer-availability admit rule,
    // [`dealer_flag_admitted`]) and then sorted by **0x4F0F50** with the comparator **0x4F1D40**:
    // era `+0x1B0` first, then class `+0x1AC`, then first year `+0x1F8` (signed word), all
    // three ascending, swapping the instant a later record compares less — not a stable sort
    // (`era_class_year_sort`, above, is the same exchange walk instruction for instruction;
    // `career.md` §10.9's "Dealer / garage order" cites the same two addresses for the
    // dealer/garage list, `App::dealer_cars`, which now shares this same routine). *(Until this
    // pass: `!c.sim.is_empty()` for the filter — 6 of the 93 sim-bearing records are kind-2 cop
    // cars with a drivable model (`Cop 930`/`930 German`/`Cop 356B`/`356B German`/`Cop 993
    // Turbo`, `+/German` pairs plus one more), wrongly admitted; and `cars.sort_by_key(|c|
    // c.year)`, which is not the original's order past row 0. Then, until this pass: no
    // `+0x204` test at all, so every kind-0 record showed regardless of `Game.GameType` — see
    // [`dealer_flag_admitted`]'s doc for the two arms and the live original check that settled
    // them; `Game.GameType` is 0 (QuickRace) at start-up, `controls.md`:9519.)*
    // (PORT-DEVIATION D68: and only the records whose model is on disk, [`generic_car_list`])
    let cars = generic_car_list(catalog, 0, model_dir);
    // `GenericCar2.Car`'s own list `[0x6919F4]` is a **separate** rebuild, not `cars` again —
    // see `FeCatalogues::cars2`'s field doc and `FeCatalogues::set_cars2`. Built here for the same chronicle
    // year `tracks_year` below starts at (`nfs_game::track_list::START_YEAR`).
    let cars2 = generic_car2_list(catalog, nfs_game::track_list::START_YEAR, model_dir);
    // **`0x4FC730`** ("reset track list") zeroes `zMergedList.Car`'s catalogue-half index —
    // among the seven `Track<i>` rows, `Knockout.TrackNumber` and `LoopedTrack.Track` it also
    // resets — and `modes.md` §2 confirms it runs **both** at accessor registration (i.e. from
    // the very first frame, before any profile) and again on every `SETTYPEQUICKRACE`/
    // `SETTYPEKNOCKOUT`/`SETTYPEQUICKKNOCKOUT` (`FeCatalogues::reset_track_rows`, ported). So the
    // catalogue always starts on row 0 — the (flag-filtered, sorted) list's first entry —
    // unless the player has picked something else.
    // *(Until 2026-09-29 the no-override default hunted the list for a modern 993 coupe
    // instead — a leftover convenience from the menu's very first cut, never RE-grounded,
    // which left every screen reached before a `SETTYPE*` reset — including this port's own
    // `--fe=QuickRace`/`quickknockout`/`knockout` scripted goldens — opening on a `911
    // Carrera` where the original opens on the catalogue's first car, `REFERENCE-2026-09-28.md`
    // "Pass 10", `QuickRace`(a). That fix (`b5f1896e`) landed on the *unfiltered* kind-0 sort's
    // row 0, `'50 356 1100 Cabriolet` — this pass's `+0x204` filter (see
    // [`dealer_flag_admitted`]) moves QuickRace's row 0 to `'59 356 A 1600 Super Convertible D`
    // instead, matching the reference capture's own read of the original's default car, `356 A
    // Convertible`, which `'50 356 1100 Cabriolet` does not.)*
    let car_idx = 0;
    // [`default_paint_colour`]/[`default_paint_row`]: `GenericCar.Colour` does not start on
    // row 0 of whichever car ends up default — its `FEColourAccessor` ctor (0x4B91F0) reads
    // `nfs5.car`'s own **record 0** once, at registration, and the row shown for the actual
    // default car is whichever of *its* rows carries that fixed colour.
    let default_paint_idx = cars.get(car_idx).map_or(0, |c| default_paint_row(default_paint_colour(catalog), &c.paint_sets));
    let mut menu0 = FeCatalogues {
        mode: nfs_game::config::cfg().nfs_menu_mode
            .as_str()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0),
        // 0x4FBC10 as the `nfs5.trk` loader's tail 0x4FBA67 runs it: before any profile, on
        // the chronicle year's initial value `[0x5DB764]` = 0x79E and `Game.GameType` 0
        tracks: track_all,
        looped: track_looped,
        tracks_year: nfs_game::track_list::START_YEAR,
        cars,
        cars2,
        track_idx: 0,
        car_idx,
        car_garage: false,
        merged_at_zero: true,
        car2_idx: 0,
        ko: Vec::new(),
        ko_sel: 0,
        opponents: 4,
        ko_opponents: 4,
        damage: true,
        difficulty: 1,
        opp_car: env_opp_car(),
        paint_idx: default_paint_idx,
        paint_custom: None,
        laps: num_laps,
        traffic: env_traffic().unwrap_or(fe.traffic_density as u32),
        cops: env_cops().unwrap_or(fe.cops),
        police: false,
        backwards,
        mirror: false,
        circuits: records.circuits(),
        looped_idx: 0,
        debug: DebugMenuState { knockout_line: "KNOCKOUT   ENTER STARTS A SERIES".into(), row: 0 },
        font: None,
    };
    menu0.fit_ko();
    menu0
}

fn run() -> Result<()> {
    let cli = cli::Cli::from_env();
    // Tooling only, not a game rule. A scripted capture (`--screenshot`, or any other scripted run, which is always `NFS_NO_FOCUS=1` too)
    // must not let wherever the operator's real mouse rests change a hover state (a row / header hover was seen to differ on `parts.png`):
    // `NFS_FE_CURSOR` parks the pointer, and `LayoutScreen::set_cursor` / `set_pointer` ignore every real `CursorMoved` once it is set. It
    // defaults to a design pixel outside the 640x480 layout unless the operator names their own. The original's front end has no notion of
    // "no pointer": a capture-determinism device only, the class of `NFS_FE_DZ`.
    // A layout sweep measures **gaps**, and a widget that is correctly blank because an animation has not started is not one
    // (`data.animating` keeps a wordwrap widget empty for its first 0x97 = 151 ticks, §4.87), so its screen clock is preloaded past
    // that wait with `NFS_FE_CLOCK=5000` (an explicit value still wins).
    // Both defaults go into the `nfs_game::config` snapshot itself (nothing writes the environment); it is taken here, before the first `cfg()` read.
    let scripted_early = cli.scripted || std::env::var_os("NFS_NO_FOCUS").is_some();
    let snapshot_fresh = nfs_game::config::init_with_defaults(
        scripted_early.then_some("-1000,-1000"),
        cli.layout_sweep.then_some("5000"),
    );
    debug_assert!(snapshot_fresh, "a `cfg()` read before the scripted-run defaults were put into the snapshot");
    // PLATFORM GLUE: `--send` / `--send-to` / `--receive` / `--import`: the game data to or from another device (`transfer_cli.rs`),
    // a console run with no window, like the export below
    if transfer_cli::run_if_requested(&cli) {
        return Ok(());
    }
    // ENHANCEMENT E41: `--export-textures <dir>`: the originals under their pack names for a player's upscaler, then quit (no window)
    if let Some(dir) = cli.export_textures.as_deref() {
        return export_textures(std::path::Path::new(dir));
    }
    // PLATFORM GLUE (`setup/`): no game data on a run that can show a window (or `--setup`): the first-start screen takes the player
    // through choosing a file or receiving the data over Wi-Fi, then the game starts below on what it installed
    if setup::wanted(&cli) {
        match setup::run(&cli)? {
            setup::Outcome::Installed => tracing::info!("setup: the game data is installed, starting the game"),
            setup::Outcome::Quit => return Ok(()),
        }
    }
    // PLATFORM GLUE: the start-up crash guard (`guard.rs`): a start after a crashed one asks for a plain GPU device
    // (a headless re-simulation makes no GPU device: nothing for the guard to protect, and a crash of it must not put the next windowed start in safe mode)
    let headless = cli.headless_resim();
    if !headless {
        guard::begin();
    } else {
        // nor any sound: the path of a machine with no sound device (`nfs_audio::mixer::no_sound`)
        nfs_audio::mixer::no_sound();
        // and no track pixels: they only reach the GPU upload
        nfs_assets::track::no_textures();
    }
    let paths = GamePaths::locate()?;
    tracing::info!(root = %paths.root.display(), "located original game data");
    // the Verok patch's `nfs5.ini` (dll 0x100022B0): `Filtering=0` is the renderer's, before it is made
    nfs_renderer::set_point_filter(!paths.nfs5_ini().filtering);
    // the strings every `Registry::load` reads after `fe.txt` (0x4B6698); PLATFORM GLUE: the port's own `--flags` stay out
    nfs_formats::fetxt::set_command_line(cli.options.clone());
    let positional = &cli.positional;
    // `--replay <file>`: play back a recording the port saved (`RE/notes/replay.md` §14.5 — the
    // original's 118 312-byte .rpl is the registry dump of §16, which `--rpl` writes)
    // `--resim <package>`: an input-exchange race from a server's record (`nfs_game::resim`); its setup is a network replay's
    let resim = match cli.resim.as_deref() {
        Some(p) => Some(app::resim::load(&paths, p, cli.resim_out.as_deref())),
        None => None,
    };
    // (with an original-format file's own car fields, `RplCar`, as `App::start_replay` reads them)
    let (replay_file, replay_rpl_car) = cli
        .replay
        .as_ref()
        .and_then(|p| {
            let d = std::fs::read(p)
                .map_err(|e| tracing::error!(error = %e, path = p, "replay unreadable"))
                .ok()?;
            let f = read_replay_file(&d).or_else(|| {
                tracing::error!(path = p, "not a replay file");
                None
            })?;
            Some((f, original_rpl_car_of(&d)))
        })
        .unzip();
    let replay_rpl_car = replay_rpl_car.flatten();
    let replay_file = replay_file.or_else(|| {
        resim.as_ref().map(|r| nfs_game::replay::ReplayFile { setup: r.setup.clone(), final_tick: r.ticks(), stream: Vec::new() })
    });
    let career_id = cli.career;
    let mission_flag = cli.mission;
    // (`NFS_FE_PLAYGAME` keeps the front end for a scripted run: the race starts from it)
    let use_menu = positional.is_empty()
        && (!cli.autotest_flag || std::env::var_os("NFS_FE_PLAYGAME").is_some() || std::env::var_os("NFS_FE_KEYS").is_some())
        && career_id.is_none()
        && !mission_flag
        && replay_file.is_none();
    // `--career <id>`: start the next event of tournament <id> from the saved career (buying the
    // cheapest eligible car when the garage has none); used for headless smoke runs
    let mut career = if use_menu || career_id.is_some() || mission_flag {
        CareerUi::load(&paths)
            .map_err(|e| tracing::warn!(error = %e, "career unavailable"))
            .ok()
    } else {
        None
    };
    let mut career_request = None;
    // `--mission`: start the current Factory Driver mission headlessly (with --autotest)
    if mission_flag && let Some(ui) = career.as_mut() {
        ui.set_mode(3);
        career_request = Some(
            ui.activate_mission()
                .ok_or_else(|| anyhow::anyhow!("cannot start a mission: {}", ui.message))?,
        );
    }
    if let (Some(id), Some(ui)) = (career_id, career.as_mut()) {
        let idx = ui
            .tournaments()
            .iter()
            .position(|t| t.id == id)
            .ok_or_else(|| anyhow::anyhow!("tournament {id} not in the current era"))?;
        ui.t_idx = idx;
        ui.ensure_car();
        ui.car_sel = 0;
        career_request = Some(
            ui.activate()
                .ok_or_else(|| anyhow::anyhow!("cannot start tournament {id}: {}", ui.message))?,
        );
    }
    let mut replay_setup = replay_file.as_ref().map(|r| r.setup.clone());
    if let Some(rs) = replay_setup.as_mut() {
        resolve_replay_car(&paths, rs);
    }
    // the race car's record of the playback, resolved as the front end's `STARTREPLAY` does (`replay_car_record`):
    // its body style, roof, family, stock parts, sound set and dials, and the race's `player_car_rec` when it is
    // the recording's own
    let (replay_car, replay_own_car) = match replay_setup.as_ref() {
        Some(rs) => replay_car_record(&paths, rs, replay_rpl_car.as_ref()),
        None => (None, false),
    };
    let track_name = replay_setup
        .as_ref()
        .map(|r| r.track.clone())
        .or(career_request.as_ref().map(|r| r.track_file.clone()))
        .or(positional.first().cloned())
        .unwrap_or_else(|| "alps".into());
    let car_name = replay_setup
        .as_ref()
        .map(|r| r.car.clone())
        .or(career_request.as_ref().map(|r| r.car.model.clone()))
        .or(positional.get(1).cloned())
        .unwrap_or_else(|| "993".into());
    let (track_name, car_name) = (track_name.as_str(), car_name.as_str());
    let t0 = Instant::now();
    let mut track = TrackAssets::load(&paths, track_name)?;
    let mut skill = None;
    if let Some(ms) = career_request.as_ref().and_then(|r| r.mission.as_ref())
        && let Some(suffix) = &ms.scene_suffix
        && let Some(scene) = track.load_scene(suffix)?
    {
        skill = Some(SkillTest::from_scene(&scene, &track.name));
        track.extra_scenes.push(scene);
    }
    // a recording's `SCENENUMBER` 0x1C: the skill test's scene the race ran in (0x4ECDF0)
    if let Some(n) = replay_setup.as_ref().and_then(|r| r.scene).filter(|n| *n > 0) {
        match track.load_scene(&format!("_st{n}.scn"))? {
            Some(scene) => {
                // the scene's triggers are the test (start pose 0x410430, arrows, cones, finish): `SkillTest`
                skill = Some(SkillTest::from_scene(&scene, &track.name));
                track.extra_scenes.push(scene);
            }
            None => tracing::error!(scene = n, "replay: the recorded skill-test scene is missing"),
        }
    }
    let car = CarAssets::load(&paths, car_name)?;
    // simulation variant: catalogue entry whose model matches, else "<car>coupe36"-style guess
    let catalog = nfs_formats::fedata::parse_car_catalog(&std::fs::read(
        paths.fe_data().join("Data").join("nfs5.car"),
    )?)?;
    // a replay's car is its record (`replay_car_record`: the catalogue's of `car_id` under the file's own fields): its body style and roof — the
    // model's box, wheels and heights the physics builds the car from — as the live race's car had
    // them (`start_from_layout`'s `with_style(variant).with_cabrio(cabrio)`); found by the network
    // replay's bit-exact comparison (`replay.md` §18.15)
    let car = match replay_car.as_ref() {
        Some(e) => car.with_style(e.variant).with_cabrio(e.cabrio),
        // TEST GLUE: a scripted `--mission` run takes the mission car's catalogue record the same way
        // (`load_career_race`: body style, roof, the parts' style overlay)
        None => match career_request.as_ref() {
            Some(r) => car
                .with_style(r.car.variant)
                .with_cabrio(r.car.cabrio)
                .with_style_overlay(r.parts.iter().flat_map(|p| p.geometry_swaps.iter().copied()).collect()),
            // TEST GLUE: `NFS_CAR_ID=<catalogue id>` gives a `<track> <car>` run that record's body
            // style and roof (e.g. 126, the Carrera RS 2.7 = the 901's style 7), for stills
            None => match std::env::var("NFS_CAR_ID").ok().and_then(|v| v.parse::<u16>().ok()).and_then(|id| catalog.iter().find(|e| e.id == id)) {
                Some(e) => {
                    let car = car.with_style(e.variant).with_cabrio(e.cabrio);
                    // TEST GLUE `NFS_TEST_OWN_PARTS=<ids,...>` here too: a garage car's installed parts' geometry swaps (the
                    // style overlay a layout race of an owned car gets, `race_start.rs`), for stills of such a car
                    match nfs_game::config::cfg().nfs_test_own_parts.as_str() {
                        Some(v) => {
                            let ids: Vec<i16> = v.split(',').filter_map(|p| p.trim().parse().ok()).collect();
                            let table = nfs_formats::career::parse_parts(&std::fs::read(paths.fe_data().join("Data").join("nfs5.prt"))?)?;
                            let swaps: Vec<[i16; 3]> = table.iter().filter(|p| ids.contains(&p.id)).flat_map(|p| p.geometry_swaps.iter().copied()).collect();
                            tracing::info!(?swaps, "TEST GLUE: the own parts' style overlay");
                            car.with_style_overlay(swaps)
                        }
                        None => car,
                    }
                }
                None => car,
            },
        },
    };
    let sim_name = replay_setup
        .as_ref()
        .map(|r| r.sim.clone())
        .or_else(|| career_request.as_ref().map(|r| r.car.sim.clone()))
        .or_else(|| positional.get(2).cloned())
        // TEST GLUE `NFS_PA_FE0`: an `fe = 0` race of the original builds the car from `default.sim` (see the
        // `NFS_PA_FE0` set-up below), so the glue takes it without a third argument too. Without it the
        // 993's own `.sim` ran (other limiter / drivetrain figures: the car left the original's trace from
        // tick 178, REFERENCE-2026-10-24-PA-SIMDRIFT.md)
        .or_else(|| std::env::var_os("NFS_PA_FE0").is_some().then(|| "default".to_string()))
        .or_else(|| {
            catalog
                .iter()
                .find(|c| c.model.eq_ignore_ascii_case(car_name) && !c.sim.is_empty())
                .map(|c| c.sim.clone())
        })
        .unwrap_or_else(|| "default".into());
    let sim = CarAssets::load_sim(&paths, &sim_name)?;
    // the car's record: a playback's (above), else the catalogue's of the sim
    let car_rec = replay_car.as_ref().or_else(|| catalog_by_sim(&catalog, &sim_name));
    let sound_set = car_rec
        .map(|c| c.sound_set.clone())
        .unwrap_or_else(|| "sd7a".into());
    let paint = replay_setup
        .as_ref()
        .map(|r| r.paint)
        .or_else(|| career_request.as_ref().map(|r| r.paint))
        .or_else(|| {
            catalog_by_sim(&catalog, &sim_name)
                .and_then(|c| c.paint_sets.first())
                .map(|p| p.colours[0])
        })
        .unwrap_or(nfs_assets::car::FALLBACK_PAINT);
    let race_class = nfs_physics::specs::race_class(&sim_name);
    let mut specs = CarSpecs::from_sim(&sim, race_class);
    // `.TRANSMISSION` (`carinfo+0xC`) of the player's car: `Car.Transmission`'s index, 1 = automatic (0x4EEF9F), the
    // same word `App::player_automatic` reads — here the command line has no front end, so the option is the
    // `NFS_CHOICE` override or the registry's `car[0].transmission` (default 0, as `choice_index`'s); and 0 whatever
    // the option says in Factory Driver mission 0x1D (the player's 0x4EEDA0 call alone, 0x4EB9C6…0x4EEF8D). A
    // recording's own word is read below. GB: the folds took `true` whatever the option said.
    let cli_automatic = {
        let over = nfs_game::config::cfg().nfs_choice.as_str().and_then(|o| {
            o.split(',').filter_map(|kv| kv.split_once('=')).find(|(k, _)| *k == "Car.Transmission").and_then(|(_, v)| v.trim().parse::<usize>().ok())
        });
        let option = over.unwrap_or_else(|| nfs_formats::fetxt::Registry::load(&paths.root).u32("car[0].transmission", 0) as usize);
        option >= 1 && !career_request.as_ref().and_then(|r| r.mission.as_ref()).is_some_and(|m| m.index == 0x1D)
    };
    if let Some(r) = &career_request {
        let family = catalog_by_sim(&catalog, &sim_name)
            .map(|c| c.sim_family.clone())
            .unwrap_or_default();
        let owned = career.as_ref().and_then(|cu| cu.pending.as_ref().and_then(|p| p.garage_idx).and_then(|i| cu.career.garage.get(i)));
        if r.parts.is_empty() && owned.is_none() {
            // no garage record and no parts of its own: a fresh `FECar` (0x4EE9A0 stock parts, 0x4EED2D
            // neutral sliders) — same as `load_career_race`'s
            let stock_ids: Vec<i16> = catalog_by_sim(&catalog, &sim_name).map(|c| c.stock_parts.clone()).unwrap_or_default();
            let table = nfs_formats::career::parse_parts(&std::fs::read(paths.fe_data().join("Data").join("nfs5.prt")).unwrap_or_default()).unwrap_or_default();
            nfs_game::career::fold_fresh_car(&mut specs, &stock_ids, &table, &family, cli_automatic);
        } else {
            specs.apply_parts(&r.parts.iter().collect::<Vec<_>>(), &family);
            // the installed-part list `car+0x768` with the garage car's carried states, as the
            // front end's start of the same event builds it (`start_career_event`)
            if owned.is_some() {
                specs.parts = nfs_game::career::installed_parts(&r.parts.iter().collect::<Vec<_>>(), owned);
            }
            // …then the sliders (0x49D290): the owned car's own, else the constructor's neutral ones
            specs.apply_setup(owned.map_or(&nfs_game::career::CAR_SETUP_DEFAULT, |o| &o.setup), cli_automatic);
        }
    } else {
        // no career request: this CLI/replay invocation's car races on its stock parts
        // (`specs.rs:49`, 0x4EE9A0's unconditional fit at `FECar::init`)
        let stock_ids: &[i16] = car_rec.map(|c| c.stock_parts.as_slice()).unwrap_or_default();
        let parts_table = nfs_formats::career::parse_parts(&std::fs::read(paths.fe_data().join("Data").join("nfs5.prt")).unwrap_or_default()).unwrap_or_default();
        let family = car_rec.map(|c| c.sim_family.clone()).unwrap_or_default();
        // the stock parts (0x4EE9A0) and the constructor's neutral sliders (0x4EED2D) through 0x49CB50;
        // `.TRANSMISSION` is the gearbox option (`cli_automatic` above: `Car.Transmission` index >= 1 = automatic)
        let before = (specs.top_speed, specs.final_drive, specs.grip, specs.transfer_div, specs.roll_gain, specs.front_weight);
        // a recording's car-info record of slot 0 (`Replay_begin` 0x413CF0's restore): its parts, their wear and
        // its sliders, parts first (0x49CB50 / 0x49D290); a file with none races the fresh catalogue car
        let recorded = replay_setup.as_ref().and_then(|r| r.player.as_ref()).and_then(|c| c.parts.as_ref().map(|ids| (c, ids)));
        if let Some((c, ids)) = recorded {
            let parts: Vec<&nfs_formats::career::Part> = ids.iter().filter_map(|id| parts_table.iter().find(|p| p.id == *id)).collect();
            specs.apply_parts(&parts, &family);
            specs.parts = parts
                .iter()
                .enumerate()
                .map(|(i, p)| nfs_physics::specs::InstalledPart::new(p.kind, p.zone_mask.map(|b| b != 0), p.condition, c.part_damage.get(i).copied().unwrap_or(p.state as f32)))
                .collect();
            // `.TRANSMISSION` of the recorded block (`carinfo+0xC`); a file from before the field: the session's
            // option, `cli_automatic` (PORT-DEVIATION D22)
            let automatic = replay_setup.as_ref().and_then(|r| r.transmission).unwrap_or(cli_automatic);
            specs.apply_setup(&c.setup.unwrap_or(nfs_game::career::CAR_SETUP_DEFAULT), automatic);
        } else {
            if replay_setup.is_some() {
                tracing::info!("replay: no car record in the setup, the car is a fresh catalogue car (PORT-DEVIATION D22)");
            }
            if std::env::var_os("NFS_PA_FE0").is_some() {
                // TEST GLUE `NFS_PA_FE0` (the trace against the original, `app/pa_trace.rs`): the car an
                // `fe = 0` race of the original builds — no parts (no `FECar`), the seventeen sliders
                // straight from `fe.txt`'s `car[0].*` keys (16.16 fixed), as the dump of its live
                // `carSpecs` block shows (grip 1.9 × (35/30·2 + 8)·0.1); the installed-part list `car+0x768` is twenty
                // records of kind 0 (dumped live, `RE/notes/REFERENCE-2026-12-08-PHYS-SCEN.md`), not `from_sim`'s fallback
                specs.parts.clear();
                let setup = app::pa_trace_fe0_setup(&paths.root, 0);
                specs.apply_setup(&setup, cli_automatic);
            } else {
                nfs_game::career::fold_fresh_car(&mut specs, stock_ids, &parts_table, &family, cli_automatic);
            }
        }
        tracing::info!(
            stock = ?stock_ids, top_speed_before = before.0, top_speed = specs.top_speed, final_drive_before = before.1, final_drive = specs.final_drive,
            grip_before = before.2, grip = specs.grip, transfer_div_before = before.3, transfer_div = specs.transfer_div,
            roll_gain_before = before.4, roll_gain = specs.roll_gain, front_weight_before = before.5, front_weight = specs.front_weight,
            "the catalogue car's stock parts and neutral set-up folded (0x4EE9A0, 0x4EED2D, 0x49CB50)"
        );
    }
    let specs = specs;
    tracing::info!(
        sim = sim_name,
        name = specs.name,
        top_speed_mps = specs.top_speed,
        grip = specs.grip,
        transfer_div = specs.transfer_div,
        roll_gain = specs.roll_gain,
        "car specs"
    );
    tracing::info!(
        track = track_name,
        car = car_name,
        secs = t0.elapsed().as_secs_f32(),
        "assets loaded"
    );
    // A scripted run (`--autotest`, `--screenshot`, `--layout-sweep`, `--record`, or `NFS_NO_FOCUS=1`)
    // must not take the keyboard focus away from whatever the user is doing: on macOS the process
    // stays an accessory (no Dock icon, never activated on launch) and its window is shown without
    // being made key. The window still appears, so the GPU path is the real one.
    let scripted = cli.scripted || std::env::var_os("NFS_NO_FOCUS").is_some();
    NO_FOCUS.store(scripted, std::sync::atomic::Ordering::Relaxed);
    // diagnostic: `NFS_PLAY_INTRO=1` keeps the start-up movies for a scripted run (see `PLAY_INTRO`)
    PLAY_INTRO.store(std::env::var_os("NFS_PLAY_INTRO").is_some(), std::sync::atomic::Ordering::Relaxed);
    // TEST GLUE `--perf-bench <frames>` (see `PERF_BENCH`)
    PERF_BENCH.store(cli.perf_bench.unwrap_or(0), std::sync::atomic::Ordering::Relaxed);
    // The window's SDL video subsystem: a scripted run is a background process (macOS: an accessory, never activated) and
    // its window is created hidden and never activated (`resume_inner`). `--resim` headless: no video at all (the
    // server has no display to open one on)
    let event_loop = if headless { None } else { Some(EventLoop::new(EventLoopOptions { background: scripted, own_touch: app::touch::enabled() }).map_err(|e| anyhow::anyhow!("SDL video: {e}"))?) };
    // `--fe` boots into the original front end instead of the text menu, on the quick-race screen
    // or on the layout named after it (`--fe carcompare`)
    let fe_start = cli.fe.clone();
    let screenshot = cli.screenshot.clone();
    let layout_sweep = cli.layout_sweep;
    // ENHANCEMENT framework: the switches — `NFS_ENH` over `enhancements.json`
    // over the default — and the mode (`NFS_ENH=off` is the hard original: no front-end additions)
    let (mut enh, enh_mode) = nfs_game::enhanced::load();
    // the previous start died = safe mode (`guard::begin`, run at the top: the plain GPU device); here also every enhancement off,
    // unless an explicit NFS_ENH names a set
    if guard::safe() && std::env::var_os("NFS_ENH").is_none_or(|v| v.is_empty()) {
        enh = nfs_renderer::Enhancements::ORIGINAL;
        let _ = nfs_game::enhanced::auto_pending(); // no GPU-class choice over it
        tracing::warn!("safe mode: every enhancement off for this start");
    } else {
        // (not safe, or NFS_ENH given: the guard's flag no longer decides)
        if std::env::var_os("NFS_ENH").is_some_and(|v| !v.is_empty()) {
            guard::clear_safe();
        }
    }
    // ENHANCEMENT E41: the textures' row is available only with a pack beside the game of which at least one image is named by a
    // texture of the install (the original mode looks for no pack file)
    if enh_mode == nfs_game::enhanced::Mode::Normal {
        let state = match nfs_assets::hdpack::HdPack::global(&paths) {
            None => nfs_renderer::HdTextures::Missing,
            Some(p) if p.matches_install(&paths) => nfs_renderer::HdTextures::Usable,
            Some(p) => {
                tracing::warn!(dir = %p.dir().display(), "HD texture pack: none of its images is named by a texture of the game, the enhanced-textures row stays off (ENHANCEMENT E41)");
                nfs_renderer::HdTextures::Unmatched
            }
        };
        nfs_renderer::set_hd_textures(state);
    }
    nfs_game::enhanced::init(enh_mode);
    // ENH-VIEW: the last run ended in the original-look view (the `0` key / the panel's «графика» row): start in it, the player's
    // levels kept for the way back (not in safe mode, which shows the original anyway, and not for an all-off set, which has no view)
    let enh_stash = (enh_mode == nfs_game::enhanced::Mode::Normal && nfs_game::enhanced::stored_view() && !guard::safe() && enh.any_on()).then_some(enh);
    if enh_stash.is_some() {
        enh = nfs_renderer::Enhancements::ORIGINAL;
        tracing::info!("the original-look view kept from the last run");
    }
    nfs_game::enhanced::set_panel_state(enh_stash.unwrap_or(enh)); // ENHANCEMENT ENH-UPSCALER: the options panel's rows follow the player's set
    tracing::info!(enhancements = %enh.describe(), hard_original = (enh_mode == nfs_game::enhanced::Mode::HardOriginal), "enhanced game");
    // the enhancements' own front-end files: without them the options show the original's tabs only (no «Улучшения» panel), which
    // a player cannot tell from a fault (GitHub #20: an archive unpacked without its `enhanced` folder)
    if enh_mode == nfs_game::enhanced::Mode::Normal {
        match nfs_game::enhanced::layouts_dir(&paths) {
            Some(d) => tracing::info!(dir = %d.display(), "enhancement panel layouts"),
            None => tracing::warn!(
                "no enhanced/layouts folder beside the game or the executable: the options have no enhancements tab (unpack the whole archive)"
            ),
        }
    }
    let fe_start = if layout_sweep { fe_start.or_else(|| Some("QuickRace".to_string())) } else { fe_start };
    // A plain launch is the original's: main 0x4B6A50 plays the intro movies (0x4DD600, unless
    // NOINTROMOVIES) and enters the front end on `"gamesetup"` (0x4B6C52, `FE_ENTRY`), with the
    // profile prompt of the first entry. The port's text menu is a developer tool and opens only
    // with `--debug-menu`; a `--layout <name>` start keeps its own screen.
    let debug_menu = cli.debug_menu;
    let fe_start = if use_menu && fe_start.is_none() && !debug_menu && !cli.layout_flag {
        Some(app::FE_ENTRY.to_string())
    } else {
        fe_start
    };
    // the views the player cycles through come from the registry, like everything else in `fe.txt`
    // a `--replay`'s own list when the file carries one (`Replay_begin` 0x413CF0 restores the block's `.CAMERA`)
    let camera_cycle = match replay_setup.as_ref().and_then(|r| r.camera.as_ref()).filter(|c| !c.is_empty()) {
        Some(c) => c.iter().map(|&v| v as u16).collect(),
        None => nfs_game::camera::cycle_from_registry(&nfs_formats::fetxt::Registry::load(&paths.root), 0),
    };
    tracing::info!(cycle = ?camera_cycle, "camera cycle");
    // diagnostic: `NFS_CAMERA=<index into the cycle>` starts on that view instead of the first
    let camera_mode = nfs_game::config::cfg().nfs_camera
        .as_str()
        .and_then(|v| v.parse::<u8>().ok())
        .unwrap_or(0);
    // (a re-simulation runs the frames the record allows: `ticks / 64` seconds of game time, plus a margin)
    let autotest = cli.autotest.or_else(|| resim.as_ref().map(|r| r.ticks() as f32 / 64.0 + 1.0));
    let follow_road = cli.follow;
    // `--net` without `--opponents` still needs one seat for the other player
    let num_opponents_default = u32::from(cli.net_flag);
    let num_opponents: u32 = replay_setup
        .as_ref()
        .map(|r| r.opponents)
        .or_else(|| career_request.as_ref().map(|r| r.opponents.len() as u32))
        .or(cli.opponents)
        .unwrap_or(num_opponents_default);
    let num_laps: u32 = replay_setup
        .as_ref()
        .map(|r| r.laps)
        .or_else(|| career_request.as_ref().map(|r| r.laps))
        .or(cli.laps)
        .unwrap_or(2)
        .max(1);
    // Quick Knockout: laps = opponents (modes.md §4)
    let num_laps = if cli.quick_knockout {
        num_opponents.max(1)
    } else {
        num_laps
    };
    // `RAND_SEED`: `fe.txt`'s `rand_seed` (see `start_race`)
    let fe_rand_seed = nfs_formats::fetxt::Registry::load(&paths.root).u32("rand_seed", 0);
    let record = cli
        .record
        .as_ref()
        .and_then(|p| {
            let mut w = std::io::BufWriter::new(std::fs::File::create(p).ok()?);
            use std::io::Write;
            writeln!(
                w,
                "tick,throttle,brake,steer,handbrake,x,y,z,vx,vy,vz,rpm,gear,slice"
            )
            .ok()?;
            Some(w)
        });
    let backwards = match &replay_setup {
        Some(r) => r.backwards,
        None => {
            cli.backwards
                || career_request
                    .as_ref()
                    .map(|r| r.backwards)
                    .unwrap_or(false)
        }
    };
    let records_path = nfs_game::config::cfg().nfs5_records_save.as_os_str()
        .map(std::path::PathBuf::from)
        .unwrap_or_else(Records::default_save_path);
    let records = Records::load(&paths, &records_path);
    // race options from the front-end registry (shipped: skill 0, one lap, no traffic, no cops)
    let fe = nfs_formats::fetxt::RaceSettings::from_registry(&nfs_formats::fetxt::Registry::load(
        &paths.root,
    ));
    let track_tables = nfs_game::track_list::TrackListTables::load(&paths);
    let (track_all, track_looped) = track_tables.build(nfs_game::track_list::START_YEAR, app::menu::all_tracks_glue(0));
    let menu = use_menu.then(|| initial_menu(&catalog, &paths.car_model_dir(), track_all, track_looped, num_laps, &fe, backwards, &records));
    if let (Some(m), Some(c)) = (&menu, career.as_mut()) {
        c.set_mode(m.mode);
    }
    let mission_start = career_request.as_ref().and_then(|r| r.mission.clone()).or_else(|| {
        // a recorded mission's launch words (`Replay_begin` restores the block the HUD reads): the mission they describe
        let rs = replay_setup.as_ref()?;
        let m = career_ui::MissionStart::from_replay_words(&paths, rs.mission.as_ref()?, rs.scene);
        if m.is_none() {
            tracing::info!("replay: the recorded mission matches no nfs5.fac record, no mission HUD (PORT-DEVIATION D22)");
        }
        m
    });

    // `--net-browse N`: probe for N seconds and print the sessions that answer, then exit. The
    // same `'w'` / `'d'` exchange the network screens run, without a window.
    if let Some(secs) = cli.net_browse {
        let mut lobby = netplay::Lobby::open("browser")?;
        let until = std::time::Instant::now() + Duration::from_secs_f32(secs);
        while std::time::Instant::now() < until {
            lobby.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        let games = lobby.rows();
        println!("{} session(s):", games.len());
        for g in &games {
            println!("  {}   {}/{}   {}   ping {}", g.name, g.players, g.limit, g.addr, g.ping.map_or("-".to_string(), |p| p.to_string()));
        }
        return Ok(());
    }

    // `--net host[:PORT]` / `--net join:HOST[:PORT]`: two copies of the port in one race.
    let net = match &cli.net {
        Some(spec) => {
            let who = cli
                .net_name
                .clone()
                .unwrap_or_else(|| {
                    if spec.starts_with("host") {
                        "host".into()
                    } else {
                        "racer".into()
                    }
                });
            Some(netplay::NetPlay::start(spec, &who)?)
        }
        None => None,
    };

    let mut audio_settings = nfs_audio::music::Settings::load(&paths.root);
    // **The front end's five level accessors start at their constructors' 0x7F, not at `fe.txt`'s
    // `MUSICLEVEL` … `AMBIENTLEVEL`**: 0x4E4910, the Audio data area's slot 0 that
    // 0x4E5D00 runs at every front-end entry (0x4D36D7), builds `Audio.MusicLevel` / `SfxLevel` /
    // `EngineLevel` / `SpeechLevel` / `AmbientLevel` with `0x4BA310(name, 0x37…0x3B, 0x7F, 0, 0x7F,
    // 0, cb)` (0x4E4928…0x4E4A5A); the third argument is the value 0x4BA362's `SetSelection` stores.
    // Nothing reads the registry words `[0x657CA0…0x657CB0]` into them (their readers are the race
    // audio's 0x4A8A80 / 0x4AB150 / 0x4AB200 / 0x4AB270 / 0x4AB360, the launch dump's 0x4B4DA0 that
    // *writes* them from the accessors, and the movie's 0x4E27BA) — only a profile's
    // `LoadAccessors` changes them. A race without the front end keeps the registry's.
    // `[0x657CA0]` as the registry load left it, before the accessors take their own
    let registry_music_level = audio_settings.music_level;
    // `[0x657C98]`, `fe.txt`'s `AUDIOQUALITY`, as the registry load left it: the first sound open
    // 0x4A6840 (main 0x4B6B09) configures the library for it, before the accessors exist
    let registry_audio_quality = audio_settings.audio_quality;
    if use_menu {
        audio_settings.front_end_defaults();
    }
    // `FEStrings.loc` / `hud.loc` in the current language (0x4E04F0, 0x41E170)
    let fe_strings = nfs_game::enhanced::port_strings(nfs_game::layout::load_strings(&paths));
    // `Replay_begin` 0x413CF0 copies the whole saved block back over `0x6573E8` (0x413DCF) and
    // restores only the machine-local options after it, so `SKILL`, `COPS` and `DAMAGE` come from
    // the replay. *(Until the audit of 2026-09-26 `--replay` took all three from the registry.)*
    let race_skill = replay_setup.as_ref().map_or(fe.skill, |r| r.skill);
    let music_names = nfs_audio::music::song_titles(&paths.game_data().join("Music")).unwrap_or_default();
    let music_lengths = nfs_audio::music::song_lengths_ms(&paths.game_data().join("Music")).unwrap_or_default();
    // The CD player's own list `[0x65B62C]`, not `fe.txt`'s `PLAYLIST=`/`NUMPLAYLISTSONGS=`
    // (`[0x657CB8]`/`[0x657CBC]`, the *race* pick `AudioLoadTrack` 0x4A88A0 reads directly and
    // `Settings::load` above already carries): `0x4BE3D0`, the CD player's song-list rescan, is
    // called exactly once — from the front-end manager's own init (`0x4D36D2`, no other caller,
    // `calls.py 0x4BE3D0`) — and it unconditionally replaces `[0x65B62C]` with a fresh vector,
    // then walks every record of the freshly rescanned `game*` table (`0x4ADE20("game*", 0)`) and
    // appends each one's stream index (disassembly at `0x4BE3D0`: the `mov dword ptr [0x65b62c],
    // eax`/`ebp` reset at `+0x1F`/`+0x26`, then the per-record `game` prefix compare at `+0xB7..
    // +0xD9` gating the same append call `0x46dae0` that `ADDSONG`'s `0x4BE670` uses). So every
    // launch starts the CD player's own selection at *every* `game*` track, independent of the
    // registry — which is exactly `native_TEST.sav`'s `CDPlayer` module on a brand-new profile
    // (14 tracks, `0..13`, `savegame.md` "Genuine save 2026-09-28"). A profile load overrides
    // this from its own `.sav` `CDPlayer` module (`apply_saved_profile`, `set_cd_playlist`); a
    // brand-new profile has none, so this start-up default is what a fresh save carries.
    audio_settings.playlist = music_names.iter().enumerate().filter(|(_, n)| nfs_audio::music::pattern_match(n, "game*")).map(|(i, _)| i).collect();
    // a `--career` race in a garage car wears the car's own appearance — its colours (a saved
    // custom one included, `OwnedCar::custom`) and race number — as the front end's start of the
    // same event does (`start_tournament_from_layout`)
    let cli_owned = career_request.as_ref().and_then(|r| {
        let ui = career.as_ref()?;
        let o = ui.career.garage.get(ui.pending.as_ref()?.garage_idx?)?;
        (!r.car.paint_sets.is_empty()).then(|| (App::paint_of(&r.car, o), o.trim.decal))
    });
    // **The command line's race options** (`RaceSetup`): a `--replay` takes the recorded block's
    // (`Replay_begin` 0x413CF0's restore), a `--career` event its own, else the flags, the
    // `NFS_*` switches and the registry. The menus write their own at their launch.
    let launch = RaceSetup {
        opponents: num_opponents,
        laps: num_laps,
        backwards,
        mirror: replay_setup
            .as_ref()
            .map(|r| r.mirror)
            .unwrap_or(cli.mirror),
        // the registry's `traffic_density`, or `NFS_TRAFFIC=0..3` for the menu-less --autotest start
        traffic_count: TRAFFIC_COUNT[replay_setup
            .as_ref()
            .map(|r| r.traffic as usize)
            .unwrap_or_else(|| env_traffic().map_or(fe.traffic_density as usize, |d| d as usize))
            .min(3)],
        traffic_ids: None,
        cops_enabled: replay_setup.as_ref().map(|r| r.cops).unwrap_or_else(|| env_cops().unwrap_or(fe.cops)),
        // the recording's `RACE_TYPE` 1 (the cops race) / `FEGAME_TYPE` 9 (a mission's two cops)
        cops_race: replay_setup.as_ref().is_some_and(|r| r.race_type == Some(1)),
        cop_count: if replay_setup.as_ref().is_some_and(|r| r.fegame_type == Some(9)) { 2 } else { 4 },
        // (TEST GLUE `NFS_PA_FE0`: an `fe = 0` race reads `fe.txt`'s `damage` key into `DAMAGE` [0x657A2C])
        damage: match replay_setup.as_ref() {
            Some(r) => r.damage,
            None if nfs_game::config::cfg().nfs_pa_fe0.is_set() => nfs_formats::fetxt::Registry::load(&paths.root).u32("damage", 1) != 0,
            None => true,
        },
        skill: race_skill,
        // a recording's `RACE_TYPE` 3 (`Replay_begin` 0x413CF0's restore); no such word: the command line's
        quick_knockout: match replay_setup.as_ref().and_then(|r| r.race_type) {
            Some(t) => t == 3,
            None => cli.quick_knockout,
        },
        career_opponents: career_request.map(|r| r.opponents),
        player_grid: None,
        look: PlayerLook { paint, owned_paint: cli_owned.map(|(p, _)| p), owned_decal: cli_owned.map(|(_, d)| d) },
    };
    let mut app = App::new(AppInit {
        paths,
        cli: &cli,
        fe_start,
        track_tables,
        menu,
        fe_strings,
        layout_sweep,
        net,
        career,
        launch,
        mission_start,
        skill,
        records,
        replay_file,
        resim,
        replay_setup,
        replay_car,
        replay_own_car,
        track_name,
        car_name,
        sim_name,
        catalog,
        paint,
        num_laps,
        num_opponents,
        fe,
        backwards,
        fe_rand_seed,
        autotest,
        records_path,
        track,
        car,
        screenshot,
        specs,
        camera_mode,
        camera_cycle,
        record,
        follow_road,
        use_menu,
        career_id,
        mission_flag,
        registry_music_level,
        registry_audio_quality,
        music_names,
        music_lengths,
        audio_settings,
        sound_set,
        enh,
        enh_mode,
        enh_stash,
    });
    // the player's key bindings are `fe.txt`'s `C1_*` lines (`nfs_input::bindings`)
    app.input.bindings = nfs_input::bindings::Bindings::from_registry(|k| app.registry.get(k));
    // …then the `Controller.*` accessors' factory values: once it has built them, 0x51E89B
    // counts the listed devices and, with more than one, runs 0x51D1D0 on row 1's (0x51F230(1))
    // and puts `Controller.AllControllers` there (slot 0x2C) — else on device 0, the keyboard.
    // Row 0 is the keyboard (`App::controller_list`), so with a pad that is row 1, the first pad.
    app.input.pads = app.gamepads.records();
    let first_pad = (!app.input.pads.is_empty()).then_some(0);
    app.fe.controllers_sel = usize::from(first_pad.is_some());
    app.input.default_controls(first_pad, |n| accessors::controller_action(n).and_then(nfs_input::binding_id));
    // 0x4DE880 at 0x4D3B76: `XXDefXX` is the state before any profile is applied
    app.fe.xxdefxx = Some(app.startup_side());
    // …and the profile's own, when it has saved any — with the rest of what `LoadInfo` restores.
    // **N03a:** not on the first entry to the front end (`FE_ENTRY`, the plain launch): 0x4D3B50
    // jumps over `LoadInfo` there (`[0x5D9158]` set) and the accessors keep their start-up values
    // until the profile chooser's `SETNAMETHENBACK` / `CREATEPLAYERDONE` loads one
    // (`fe_callbacks.rs`, both call `apply_saved_profile`). `--fe=<screen>`, `--layout`,
    // `--career`, `--mission` and every race start never meet the chooser and keep the profile.
    if !(app.fe.menu.is_some() && app.fe.layout_name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(app::FE_ENTRY))) {
        app.apply_saved_profile(false);
    }
    // a network race's replay file: its humans, their cars and the traffic (`replay.md` §18.15)
    app.apply_replay_net();
    // every `<Axis>.Min` / `.Max` starts at 0 / 0x80 (0x51E546, 0x51E550), the `.Max` clamped to the
    // range's last index 127 by `SetSelection` 0x4BC240
    app.input.axis_bands = [[0, 127]; 8];
    match event_loop {
        #[cfg(not(target_os = "ios"))]
        Some(event_loop) => event_loop.run_app(&mut app)?,
        #[cfg(target_os = "ios")]
        Some(event_loop) => event_loop.spawn_app(app, guard::end)?,
        None => app.run_headless(),
    }
    Ok(())
}


