//! What the command line starts: the career's race, the car and its specs, the enhancements (`run` in `main.rs`).

use crate::*;
use crate::career_ui::StartRequest;
use nfs_formats::fedata::CarCatalogEntry;

/// The race the command line starts from the saved career: `--mission`, `--career <id>`.
pub(crate) fn career_request(cli: &cli::Cli, mut career: Option<&mut CareerUi>) -> Result<Option<StartRequest>> {
    let mut career_request = None;
    // `--mission`: start the current Factory Driver mission headlessly (with --autotest)
    if cli.mission && let Some(ui) = career.as_deref_mut() {
        ui.set_mode(3);
        career_request = Some(
            ui.activate_mission()
                .ok_or_else(|| anyhow::anyhow!("cannot start a mission: {}", ui.message))?,
        );
    }
    if let (Some(id), Some(ui)) = (cli.career, career.as_deref_mut()) {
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
    Ok(career_request)
}

/// The car's model with the body style, the roof and the parts' overlay of the record it races as.
pub(crate) fn styled_car(paths: &GamePaths, car: CarAssets, catalog: &[CarCatalogEntry], replay_car: Option<&CarCatalogEntry>, career_request: Option<&StartRequest>) -> Result<CarAssets> {
    Ok(match replay_car {
        Some(e) => car.with_style(e.variant).with_cabrio(e.cabrio),
        // TEST GLUE: a scripted `--mission` run takes the mission car's catalogue record the same way
        // (`load_career_race`: body style, roof, the parts' style overlay)
        None => match career_request {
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
    })
}

/// Where the command line's car comes from.
pub(crate) struct CarSource<'a> {
    pub(crate) catalog: &'a [CarCatalogEntry],
    /// the car's catalogue record: a playback's, else the one of its `.sim`
    pub(crate) record: Option<&'a CarCatalogEntry>,
    pub(crate) career: Option<&'a CareerUi>,
    pub(crate) career_request: Option<&'a StartRequest>,
    pub(crate) replay_setup: Option<&'a nfs_game::replay::ReplaySetup>,
}

/// The specs the command line's car races with: the `.sim` with its parts and sliders folded in.
pub(crate) fn car_specs(paths: &GamePaths, sim: &nfs_formats::sim::CarSim, sim_name: &str, source: &CarSource) -> CarSpecs {
    let CarSource { catalog, record: car_rec, career, career_request, replay_setup } = *source;
    let mut specs = CarSpecs::from_sim(sim, nfs_physics::specs::race_class(sim_name));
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
        option >= 1 && !career_request.and_then(|r| r.mission.as_ref()).is_some_and(|m| m.index == 0x1D)
    };
    if let Some(r) = career_request {
        let family = catalog_by_sim(catalog, sim_name)
            .map(|c| c.sim_family.clone())
            .unwrap_or_default();
        let owned = career.and_then(|cu| cu.pending.as_ref().and_then(|p| p.garage_idx).and_then(|i| cu.career.garage.get(i)));
        if r.parts.is_empty() && owned.is_none() {
            // no garage record and no parts of its own: a fresh `FECar` (0x4EE9A0 stock parts, 0x4EED2D
            // neutral sliders) — same as `load_career_race`'s
            let stock_ids: Vec<i16> = catalog_by_sim(catalog, sim_name).map(|c| c.stock_parts.clone()).unwrap_or_default();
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
        let recorded = replay_setup.and_then(|r| r.player.as_ref()).and_then(|c| c.parts.as_ref().map(|ids| (c, ids)));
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
            let automatic = replay_setup.and_then(|r| r.transmission).unwrap_or(cli_automatic);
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
    specs
}

/// The enhancements this start runs with, their mode, and the player's set kept aside while the original-look view is on.
pub(crate) fn enhancements(paths: &GamePaths) -> (nfs_renderer::Enhancements, nfs_game::enhanced::Mode, Option<nfs_renderer::Enhancements>) {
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
        let state = match nfs_assets::hdpack::HdPack::global(paths) {
            None => nfs_renderer::HdTextures::Missing,
            Some(p) if p.matches_install(paths) => nfs_renderer::HdTextures::Usable,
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
    nfs_game::enhanced::set_touch_row(app::touch::enabled()); // PLATFORM GLUE (GitHub #39): the steering's row, phones and tablets only
    nfs_game::enhanced::set_panel_state(enh_stash.unwrap_or(enh)); // ENHANCEMENT ENH-UPSCALER: the options panel's rows follow the player's set
    tracing::info!(enhancements = %enh.describe(), hard_original = (enh_mode == nfs_game::enhanced::Mode::HardOriginal), "enhanced game");
    // the enhancements' own front-end files: without them the options show the original's tabs only (no «Улучшения» panel), which
    // a player cannot tell from a fault (GitHub #20: an archive unpacked without its `enhanced` folder)
    if enh_mode == nfs_game::enhanced::Mode::Normal {
        match nfs_game::enhanced::layouts_dir(paths) {
            Some(d) => tracing::info!(dir = %d.display(), "enhancement panel layouts"),
            None => tracing::warn!(
                "no enhanced/layouts folder beside the game or the executable: the options have no enhancements tab (unpack the whole archive)"
            ),
        }
    }
    (enh, enh_mode, enh_stash)
}
