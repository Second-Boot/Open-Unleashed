use super::*;

/// The network bar (`+0x198`) neither draws nor tests quit / speed / save, so their hover counts never rise and no
/// tooltip comes for them; cells 1 and 2 read 18163 / 18164 (0x42DD3A…0x42DD80).
#[test]
fn the_network_bar_counts_no_hover_on_quit_speed_and_save_and_has_its_own_tooltips() {
    let (cells, frame) = control_bar(640.0, 480.0);
    for (cell, counts) in [(1usize, true), (2, true), (3, false), (4, false), (6, false), (5, true)] {
        let mut b = BarState::new();
        let (cx, cy) = (cells[cell].0 as i32 + 2, cells[cell].1 as i32 + 2);
        for _ in 0..0x30 {
            b.count(&cells, frame, Some((cx, cy)), true);
        }
        assert_eq!(b.hover[cell] >= 0x28, counts, "cell {cell}");
    }
    assert_eq!((bar_tooltip(1, false, true), bar_tooltip(2, false, true), bar_tooltip(2, true, true)), (18163, 18164, 18164));
    assert_eq!((bar_tooltip(1, false, false), bar_tooltip(2, false, false), bar_tooltip(2, true, false)), (18148, 18149, 18173));
    assert!([3, 4, 6].iter().all(|&i| is_cell_off_in_network(i)) && ![0, 1, 2, 5].iter().any(|&i| is_cell_off_in_network(i)));
}

/// The bar's own state: the speed step, the auto-hide count, the pin and the fade (0x42D880,
/// 0x42D22F, 0x425CF5, 0x4349F0).
#[test]
fn the_bar_hides_and_fades_as_0x42d1e0() {
    let (cells, frame) = control_bar(640.0, 480.0);
    let mut b = BarState::new();
    // +0x174: 5 → 6 → 7 → 8 → 5 answers double, quarter, half, normal
    let seen: Vec<Speed> = (0..4).map(|_| b.press_speed()).collect();
    assert_eq!(seen, [Speed::Double, Speed::Quarter, Speed::Half, Speed::Normal]);
    // the first frame opens it (state 0, away 0) and it fades in over 48 ticks
    b.count(&cells, frame, None, false);
    b.transition(100);
    assert_eq!((b.state, b.stamp), (1, 100));
    assert_eq!(b.pct(100), Some(0));
    assert_eq!(b.pct(124), Some(50));
    assert_eq!(b.pct(200), Some(100));
    // forty frames off the bar (the first counted above) close it; it never reaches state 3
    // or 0 again
    for _ in 0..0x26 {
        b.count(&cells, frame, None, false);
        b.transition(300);
    }
    assert_eq!(b.state, 1);
    b.count(&cells, frame, None, false);
    b.transition(300);
    assert_eq!((b.state, b.away), (2, 0x28));
    assert_eq!(b.pct(300 + 48), Some(0));
    assert_eq!(b.pct(1000), Some(0));
    // a dialog pins it open; its end zeroes the count
    b.pin(true);
    b.transition(400);
    assert_eq!(b.state, 1);
    b.pin(false);
    assert_eq!((b.pinned, b.away), (false, 0));
    // the pointer back on the frame (edges inside) zeroes the count, a cell counts its hover
    b.count(&cells, frame, Some((frame.0 as i32 + 333, frame.1 as i32 + 24)), false);
    assert_eq!(b.away, 0);
    let (cx, cy) = (cells[4].0 as i32 + 3, cells[4].1 as i32 + 3);
    for _ in 0..50 {
        b.count(&cells, frame, Some((cx, cy)), false);
    }
    assert_eq!(b.hover, [0, 0, 0, 0, 0x28, 0, 0]);
    b.count(&cells, frame, Some((frame.0 as i32 + 334, frame.1 as i32)), false);
    assert_eq!((b.away, b.hover[4]), (1, 0));
}

/// 0x42D880's answers, cell by cell, and the speed cell's cycle through the jump table 0x42DCF8.
#[test]
fn the_bar_cells_answer_as_0x42d880() {
    let codes: Vec<Option<u8>> = (0..7).map(|c| bar_event(c, &mut BarState::new(), false).map(BarEvent::code)).collect();
    assert_eq!(codes, [Some(6), Some(7), Some(8), Some(9), Some(0xB), Some(0xE), Some(0xF)]);
    let net: Vec<Option<u8>> = (0..7).map(|c| bar_event(c, &mut BarState::new(), true).map(BarEvent::code)).collect();
    assert_eq!(net, [Some(6), Some(0x17), Some(0x16), None, None, Some(0xE), None]);
    // +0x174: 5 → 6 → 7 → 8 → 5 is 0xB, 0xC, 0xD, 0xA
    let mut b = BarState::new();
    let seen: Vec<u8> = (0..4).map(|_| bar_event(4, &mut b, false).map_or(0, BarEvent::code)).collect();
    assert_eq!(seen, [0xB, 0xC, 0xD, 0xA]);
    // the step is the bar's, not the playback's speed: a playback start leaves it (0x413ECF
    // writes `[0x606864]` only), the `rest` cell puts it back to 5 (0x42D984)
    bar_event(4, &mut b, false);
    assert_eq!(b.step, 6);
    assert_eq!(bar_event(1, &mut b, false), Some(BarEvent::Restart));
    assert_eq!((b.step, bar_event(4, &mut b, false)), (5, Some(BarEvent::Speed(Speed::Double))));
    // both edges are inside the cell (`jl` / `jg`), the gap between cells is not
    let (cells, _) = control_bar(640.0, 480.0);
    let (x0, y0) = (cells[0].0 as i32, cells[0].1 as i32);
    assert_eq!(bar_cell_at(&cells, x0, y0), Some(0));
    assert_eq!(bar_cell_at(&cells, x0 + 21, y0 + 18), Some(0));
    assert_eq!(bar_cell_at(&cells, x0 + 22, y0), None);
    assert_eq!(bar_cell_at(&cells, x0 + 51, y0 + 9), Some(1));
    assert_eq!(bar_cell_at(&cells, x0 + 6 * 51 + 3, y0 - 1), None);
}

#[test]
fn rle_matches_the_originals_shape_and_costs() {
    // A constant channel is the best case: FF n v behind the length byte.
    let e = rle8(&[7; 8]);
    assert_eq!(e, [4, 0xFF, 8, 7]);
    // Eight distinct bytes are the worst case: all literal.
    let e = rle8(&[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(e, [9, 1, 2, 3, 4, 5, 6, 7, 8]);
    // A run of exactly three is worth encoding; two are not.
    assert_eq!(rle8(&[1, 1, 2, 2, 2, 3, 4, 5]), [9, 1, 1, 0xFF, 3, 2, 3, 4, 5]);
    for ch in [[0u8; 8], [1, 1, 1, 1, 2, 2, 2, 2], [9, 9, 3, 3, 3, 3, 3, 1]] {
        let e = rle8(&ch);
        let (back, used) = unrle8(&e).unwrap();
        assert_eq!(back, ch);
        assert_eq!(used, e.len());
    }
}

#[test]
fn a_block_costs_between_20_and_35_bytes() {
    let mut r = Replay::new();
    for _ in 0..8 {
        r.record(Packet { buttons: 0, steer: 0, throttle: 0x40, brake: 0 }, Ramp::default(), 0);
    }
    assert_eq!(r.written(), 20, "three constant channels");
    let mut r = Replay::new();
    for i in 0..8 {
        r.record(Packet { buttons: i, steer: i as i8, throttle: i, brake: 0x7E - i }, Ramp::default(), 0);
    }
    assert_eq!(r.written(), 35, "nothing compresses");
}

#[test]
fn record_then_play_returns_the_same_inputs() {
    let samples: Vec<Packet> = (0..24).map(|i| Packet { buttons: u8::from(i % 7 == 0), steer: (i as i32 % 127 - 63) as i8, throttle: (i * 5) % 0x7F, brake: (i * 3) % 0x7F }).collect();
    let ramp = Ramp { steer: true, gas: false, brake: true };
    let mut rec = Replay::new();
    for p in &samples {
        rec.record(*p, ramp, 0);
    }
    let mut play = Replay::playing(rec.stream().to_vec(), 0);
    assert_eq!(play.stream(), rec.stream(), "a playback saves the stream it plays (0x413FD0)");
    for p in &samples {
        assert_eq!(play.playback(), *p);
        assert_eq!(play.ramp, ramp, "the .RAMP* flags travel with the sample");
    }
    // Past the end the stream reports exhaustion and the car coasts.
    assert_eq!(play.playback(), Packet::default());
    assert_eq!(play.mode, Mode::Exhausted);
}

#[test]
fn the_automatic_replay_plays_the_buffer_in_place() {
    // 20 samples: two blocks flushed, four samples of a third never are
    let samples: Vec<Packet> = (0..20).map(|i| Packet { buttons: 0, steer: i as i8 - 10, throttle: i as u8, brake: 0 }).collect();
    let mut r = Replay::new();
    r.start_race();
    for p in &samples {
        r.record(*p, Ramp::default(), 0);
    }
    // 0x4B6F0C `[0x5E99F4] = 2`, then the race's restart 0x413EA0
    r.replay_in_place();
    r.start_race();
    assert_eq!(r.mode, Mode::Playing);
    for p in &samples[..16] {
        assert_eq!(r.playback(), *p);
    }
    assert_eq!(r.playback(), Packet::default());
    assert_eq!(r.mode, Mode::Exhausted);
}

#[test]
fn steering_is_never_a_zero_byte() {
    // The +0x40 bias is what makes the end-of-stream test work.
    let mut r = Replay::new();
    for s in [-63i8, 0, 63] {
        for _ in 0..8 {
            r.record(Packet { steer: s, ..Default::default() }, Ramp::default(), 0);
        }
    }
    assert!(r.stream().iter().take(8).all(|b| *b != 0));
    assert!(r.stream()[20..28].iter().all(|b| *b != 0));
}

#[test]
fn the_buffer_guard_stops_recording_and_keeps_the_tick() {
    let mut r = Replay::new();
    let mut tick = 0u64;
    // Worst-case blocks (35 B) until the guard trips.
    while r.mode == Mode::Recording {
        for i in 0..8u8 {
            r.record(Packet { buttons: i, steer: i as i8, throttle: i, brake: 0x7E - i }, Ramp::default(), tick);
        }
        tick += 16;
    }
    assert_eq!(r.mode, Mode::Full);
    assert!(r.written() + HEAD_ROOM >= STREAM_LEN);
    assert_eq!(r.final_tick, tick - 16, "the final tick is the block that would not fit");
    // 102 272 usable bytes / 35 per block ≈ 2 922 blocks ≈ 730 s of race.
    assert!((700..780).contains(&(r.final_tick / 64)), "{}", r.final_tick / 64);
    // …and every later refused block moves it on (0x414086 has no mode test)
    let written = r.written();
    for i in 0..8u8 {
        r.record(Packet { buttons: i, ..Default::default() }, Ramp::default(), tick);
    }
    assert_eq!((r.mode, r.written(), r.final_tick), (Mode::Full, written, tick));
}

#[test]
fn controls_round_trip_through_the_packet() {
    let c = Controls { throttle: 200, brake: 40, steer: -100, handbrake: true, command: 0 };
    let p = Packet::from_controls(&c);
    assert_eq!((p.throttle, p.brake, p.steer, p.buttons), (100, 20, -50, 1));
    let back = p.to_controls();
    assert_eq!((back.throttle, back.brake, back.steer, back.handbrake), (200, 40, -100, true));
    // the command code rides in bits 3..7 (a shift-down, code 3, is 0x18)
    let p = Packet::from_controls(&Controls { command: 3, ..c });
    assert_eq!(p.buttons, 0x19);
    assert_eq!(p.to_controls().command, 3);
}

/// PAD-END2: the recorder stores the whole buttons byte as 0x4143F0 does — the reset (command 5, bits
/// 3..7 = 0x28) and the horn (bit 1) of the packet — and a playback gives both back; a stream recorded
/// without them (an older port file) plays with neither.
#[test]
fn a_stream_carries_the_reset_and_the_horn() {
    let c = Controls { throttle: 100, brake: 0, steer: 20, handbrake: false, command: 5 };
    let mut r = Replay::new();
    for i in 0..16u64 {
        // the reset on sample 3, the horn on samples 3..6, a handbrake without either on sample 9
        let (cmd, horn) = (if i == 3 { 5 } else { 0 }, (3..6).contains(&i));
        let c = Controls { command: cmd, handbrake: i == 9, ..c };
        assert_eq!(r.step(c, horn, Ramp::default(), i).command, cmd);
    }
    let mut p = Replay::playing(r.stream().to_vec(), 16);
    for i in 0..16u64 {
        let got = p.step(Controls::default(), false, Ramp::default(), i);
        assert_eq!(got.command, if i == 3 { 5 } else { 0 }, "sample {i}");
        assert_eq!(p.horn, (3..6).contains(&i), "sample {i}");
        assert_eq!(got.handbrake, i == 9);
    }
    // an older stream (no reset, no horn) plays as it always did
    let mut old = Replay::new();
    for i in 0..8u64 {
        old.step(Controls { command: 0, ..c }, false, Ramp::default(), i);
    }
    let mut p = Replay::playing(old.stream().to_vec(), 8);
    for i in 0..8u64 {
        assert_eq!(p.step(Controls::default(), true, Ramp::default(), i).command, 0);
        assert!(!p.horn, "playback ignores the live horn");
    }
}

#[test]
fn playback_ends_once_exhausted_past_tick_64() {
    assert!(!playback_over(Mode::Exhausted, 64), "0x415CC2: jle 0x415CE8 at exactly 0x40");
    assert!(playback_over(Mode::Exhausted, 65));
    assert!(!playback_over(Mode::Playing, 5000));
}

#[test]
fn playback_speed_is_tick_decimation() {
    assert_eq!((0..8).map(|t| Speed::Half.ticks_at(t)).sum::<u32>(), 4);
    assert_eq!((0..8).map(|t| Speed::Quarter.ticks_at(t)).sum::<u32>(), 2);
    assert_eq!((0..8).map(|t| Speed::Normal.ticks_at(t)).sum::<u32>(), 8);
    assert_eq!((0..8).map(|t| Speed::Double.ticks_at(t)).sum::<u32>(), 16);
    assert_eq!(Speed::Quarter.camera_lag(), 0.0025);
}

/// §8's two rules for the playback camera cycle.
#[test]
fn playback_camera_cycle() {
    // the "TV" camera falls back to id 3 on a track with no camera nodes
    assert_eq!(apply_camera(0x14, true), 0x14);
    assert_eq!(apply_camera(0x14, false), 3);
    assert_eq!(apply_camera(0x0A, false), 0x0A);
    // 0x0B `SplineCam` is stepped over on skidpad only (the `_stricmp` at 0x4149A3 equal)
    assert_eq!(CAMERA_IDS[1], 0x0A);
    assert_eq!(next_camera(0, false), 1, "0x14 -> 0x0A");
    assert_eq!(next_camera(1, false), 2, "off skidpad 0x0B is offered");
    assert_eq!(next_camera(1, true), 3, "on skidpad 0x0A skips 0x0B to 0x08");
    assert_eq!(next_camera(8, false), 0, "the ninth wraps to the first");
}

#[test]
fn the_port_file_round_trips() {
    let f = ReplayFile {
        setup: ReplaySetup { track: "coastal".into(), car: "993".into(), sim: "993turbo".into(), car_id: 154, paint: [1, 2, 3], laps: 3, opponents: 5, traffic: 2, cops: true, damage: true, backwards: true, mirror: false, seed: 12345, skill: 1, driver_name: "Kostya".into(), net: None, race_type: None, fegame_type: None, camera: None, ..Default::default() },
        final_tick: 40_000,
        stream: (0..500).map(|i| (i % 251 + 1) as u8).collect(),
    };
    let d = f.write();
    assert_eq!(&d[..8], FILE_MAGIC, "a port replay can never be mistaken for the original's .rpl");
    assert_eq!(ReplayFile::parse(&d), Some(f));
    assert_eq!(ReplayFile::parse(&d[..20]), None);
    assert_eq!(ReplayFile::parse(b"not a replay file at all"), None);
}

/// A mod car's own record (tag 3) comes back whole, alone or after the other sections; a file
/// without it — every file written before the field — still reads, with none.
#[test]
fn the_player_record_section_round_trips() {
    let rec: Vec<u8> = (0..nfs_formats::fedata::CAR_RECORD_SIZE).map(|i| (i % 253) as u8).collect();
    let plain = ReplaySetup { track: "alps".into(), car: "914-6GT".into(), sim: "914-6GT".into(), car_id: 128, ..Default::default() };
    let fuller = ReplaySetup { race_type: Some(0), fegame_type: Some(0), camera: Some(vec![1, 2]), transmission: Some(true), mission: Some([1; 12]), ..plain.clone() };
    for s in [plain.clone(), fuller] {
        let without = ReplayFile { setup: s.clone(), final_tick: 9, stream: vec![3, 4] };
        assert_eq!(ReplayFile::parse(&without.write()), Some(without.clone()));
        let with = ReplayFile { setup: ReplaySetup { car_record: Some(rec.clone()), ..s }, final_tick: 9, stream: vec![3, 4] };
        let d = with.write();
        assert_eq!(ReplayFile::parse(&d), Some(with));
        assert_eq!(ReplayFile::parse(&d[..d.len() - 1]), None, "a cut record is not a replay");
    }
    // the block's `SPEEDUNITS` (tag 4), alone and after the record
    for s in [ReplaySetup { speed_units: Some(1), ..plain.clone() }, ReplaySetup { speed_units: Some(0), car_record: Some(rec.clone()), ..plain.clone() }] {
        let f = ReplayFile { setup: s, final_tick: 9, stream: vec![3, 4] };
        let d = f.write();
        assert_eq!(ReplayFile::parse(&d), Some(f));
        assert_eq!(ReplayFile::parse(&d[..d.len() - 1]), None, "a cut word is not a replay");
    }
    // the block's Display globals (tag 5), alone and after `SPEEDUNITS`
    let disp: [u32; DISPLAY_COUNT] = std::array::from_fn(|k| k as u32 * 3 + 1);
    for s in [ReplaySetup { display: Some(disp), ..plain.clone() }, ReplaySetup { speed_units: Some(1), display: Some(disp), ..plain.clone() }] {
        let f = ReplayFile { setup: s, final_tick: 9, stream: vec![3, 4] };
        let d = f.write();
        assert_eq!(ReplayFile::parse(&d), Some(f));
        assert_eq!(ReplayFile::parse(&d[..d.len() - 1]), None, "a cut word is not a replay");
    }
    // the plain setup without a record writes no trailing section at all, as before the field
    let f = ReplayFile { setup: plain, final_tick: 9, stream: vec![3, 4] };
    assert_eq!(*f.write().last().unwrap(), 0, "ends with the network flag");
}

#[test]
fn the_launch_block_words_round_trip_and_an_old_file_reads_none() {
    let mut setup = ReplaySetup { track: "coastal".into(), car: "993".into(), sim: "993".into(), car_id: 154, paint: [1, 2, 3], laps: 3, opponents: 5, traffic: 2, ..Default::default() };
    // a file written before the trailing section: no race type, game type or camera
    let old = ReplayFile { setup: setup.clone(), final_tick: 9, stream: vec![1, 2, 3] };
    let d = old.write();
    let back = ReplayFile::parse(&d).unwrap();
    assert_eq!((back.setup.race_type, back.setup.fegame_type, back.setup.camera), (None, None, None));
    // with the section (Quick Knockout, a career event's camera list)
    setup.race_type = Some(3);
    setup.fegame_type = Some(1);
    setup.camera = Some(vec![1, 0, 2, 7]);
    let f = ReplayFile { setup: setup.clone(), final_tick: 9, stream: vec![1, 2, 3] };
    let d = f.write();
    assert_eq!(ReplayFile::parse(&d), Some(f));
    // a reader of the old layout stops after the network byte: the new section only appends
    assert_eq!(d.len(), old.write().len() + 1 + 2 + 1 + 16);
    // the original's block: RACE_TYPE +0x04, FEGAME_TYPE +0x00, `.CAMERA` slot 0 +0xCA4 +0x208
    let rpl = original_rpl(&setup, 9, &[1, 2, 3], Ramp::default(), 7);
    let at = |o: usize| u32::from_le_bytes(rpl[o..o + 4].try_into().unwrap());
    assert_eq!((at(0x04), at(0x00)), (3, 1));
    assert_eq!([at(0xCA4 + 0x208), at(0xCA4 + 0x20C), at(0xCA4 + 0x210), at(0xCA4 + 0x214)], [1, 0, 2, 7]);
    assert_eq!(at(0xCA4 + 0x218), 0, "the next field (`.COLORCONFIG`) is untouched");
    let (p, _, _) = parse_original_rpl(&rpl).unwrap();
    assert_eq!((p.race_type, p.fegame_type, p.camera), (Some(3), Some(1), Some(vec![1, 0, 2, 7])));
}

#[test]
fn the_car_info_records_round_trip_through_both_files() {
    // slot 0's parts / wear / sliders / start damage, the opponents' records, `SCENENUMBER`, `DERBY`
    let player = CarRecord {
        car_id: 107,
        paint: [9, 8, 7],
        name: "ANNA".into(),
        decal: -1,
        parts: Some(vec![52, 629, 42]),
        part_damage: vec![7.5, 0.0, 1.25],
        damage: [18.0, 17.5, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 3.0],
        setup: Some([50.0, 50.0, 50.0, 0.0, 0.0, 0.0, 1.0, 30.0, 30.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 2.0]),
        ..Default::default()
    };
    let opp = |id: u16, grid: Option<u32>, skill: bool| CarRecord {
        car_id: id,
        paint: [1, 2, 3],
        name: format!("opp{id}"),
        grid,
        decal: 12,
        personality: if skill { 4 } else { 0 },
        difficulty: 1.0,
        skill: skill.then_some([[0.5, 0.1], [0.6, 0.2], [0.7, 0.3], [0.8, 0.4]]),
        parts: skill.then(|| vec![11, 12]),
        ..Default::default()
    };
    let setup = ReplaySetup {
        track: "monaco1".into(),
        car: "356".into(),
        car_id: 107,
        laps: 2,
        opponents: 2,
        player: Some(player.clone()),
        opponent_cars: Some(vec![opp(30, Some(3), true), opp(31, None, false)]),
        scene: Some(3),
        derby: Some(true),
        nocollision: Some(false),
        transmission: Some(false),
        opponent_transmission: Some(true),
        mission: Some([3011, 0, 0, 3012, 3013, 0, 90, -1, -1, 5, 2, 0]),
        fegame_type: Some(9),
        ..Default::default()
    };
    // the port's own file: a file without the section reads none, with it everything comes back
    let old = ReplayFile { setup: ReplaySetup { player: None, opponent_cars: None, scene: None, derby: None, nocollision: None, transmission: None, opponent_transmission: None, mission: None, ..setup.clone() }, final_tick: 5, stream: vec![1] };
    assert_eq!(ReplayFile::parse(&old.write()).unwrap().setup.player, None);
    let f = ReplayFile { setup: setup.clone(), final_tick: 5, stream: vec![1, 2] };
    assert_eq!(ReplayFile::parse(&f.write()), Some(f));
    // the original's `.rpl`: the car-info records at slot 0 and 1...
    let rpl = original_rpl(&setup, 5, &[1], Ramp::default(), 3);
    let (back, _, _) = parse_original_rpl(&rpl).unwrap();
    assert_eq!(back.scene, Some(3));
    assert_eq!(back.derby, Some(true));
    assert_eq!(back.mission, setup.mission, "the twelve mission words at their block offsets");
    assert_eq!(u32::from_le_bytes(rpl[0x43C..0x440].try_into().unwrap()), 90);
    assert_eq!(back.transmission, Some(false), "a manual gearbox's word 0 at slot 0 +0xC");
    assert_eq!(u32::from_le_bytes(rpl[0xCA4 + 0xC..0xCA4 + 0x10].try_into().unwrap()), 0);
    assert_eq!(back.opponent_transmission, Some(true), "the opponents' word 1 at slot 1 +0xC");
    let p = back.player.unwrap();
    assert_eq!((p.car_id, p.parts.clone(), p.part_damage.clone(), p.damage, p.setup), (107, player.parts.clone(), player.part_damage.clone(), player.damage, player.setup));
    let o = back.opponent_cars.unwrap();
    assert_eq!(o.len(), 2);
    assert_eq!((o[0].car_id, o[0].grid, o[0].decal, o[0].personality, o[0].paint, o[0].name.as_str()), (30, Some(3), 12, 4, [1, 2, 3], "opp30"));
    assert_eq!(o[0].skill, setup.opponent_cars.as_ref().unwrap()[0].skill);
    assert_eq!(o[0].parts, Some(vec![11, 12]));
    // a car with no recorded grid takes the sequential slot 0x4ECF00 gives (`n_cars - slot`): 3 - 2 = 1 (pole = 1)
    assert_eq!((o[1].car_id, o[1].grid, o[1].skill.is_none()), (31, Some(0), true));
    // the words sit where `replay.md` 16.2 puts them: `.PARTINDEX` +0x28, `.PARTDAMAGE` +0x78, `.DAMAGEZONES` +0xC8,
    // `.SCENENUMBER` +0x898, `DERBY` +0x18
    let at = |o: usize| u32::from_le_bytes(rpl[o..o + 4].try_into().unwrap());
    assert_eq!((at(0xCA4 + 0x28), at(0xCA4 + 0x2C), f32::from_bits(at(0xCA4 + 0x78))), (52, 629, 7.5));
    assert_eq!(f32::from_bits(at(0xCA4 + 0xC8)), 18.0);
    assert_eq!((at(0x898), at(0x18)), (3, 1));
    // the first slider is `.FRONTDOWNFORCE` 0x22F at +0x114, `trunc(v * 65536)` (0x4A5400)
    assert_eq!(at(0xCA4 + 0x114), 50 * 65536);
}

/// Refactor guard: a truncated or foreign file must never panic the readers — the user can
/// drop any file in — and the full ones still read back whole. Every prefix of a fully populated port
/// file and of an original `.rpl` (up to a few bytes past the fixed snapshot) is parsed.
#[test]
fn no_prefix_of_a_replay_file_panics_a_reader() {
    let car = |id: u16, skill: bool| CarRecord {
        car_id: id,
        paint: [1, 2, 3],
        name: format!("car{id}"),
        grid: Some(2),
        decal: 5,
        personality: i16::from(skill),
        difficulty: 1.0,
        skill: skill.then_some([[0.5, 0.1], [0.6, 0.2], [0.7, 0.3], [0.8, 0.4]]),
        parts: Some(vec![11, 12, 13]),
        part_damage: vec![1.0, 2.0, 3.0],
        damage: [1.0; 10],
        setup: Some([0.5; 17]),
        livery: skill.then_some(Livery { stripe1: [4, 5, 6], stripe2: [7, 8, 9], interior: [10, 11, 12], package: 3 }),
    };
    let setup = ReplaySetup {
        track: "monaco1".into(),
        car: "356".into(),
        sim: "356a".into(),
        car_id: 107,
        paint: [1, 2, 3],
        laps: 2,
        opponents: 2,
        driver_name: "ANNA".into(),
        player: Some(car(107, false)),
        opponent_cars: Some(vec![car(30, true), car(31, false)]),
        scene: Some(3),
        derby: Some(true),
        nocollision: Some(false),
        transmission: Some(false),
        opponent_transmission: Some(true),
        mission: Some([3011, 0, 0, 3012, 3013, 0, 90, -1, -1, 5, 2, 0]),
        race_type: Some(3),
        fegame_type: Some(9),
        camera: Some(vec![1, 0, 2, 7]),
        ..Default::default()
    };
    let f = ReplayFile { setup: setup.clone(), final_tick: 77, stream: (0..300).map(|i| (i % 251 + 1) as u8).collect() };
    let d = f.write();
    assert_eq!(ReplayFile::parse(&d), Some(f), "the whole file reads back");
    for n in 0..d.len() {
        let _ = ReplayFile::parse(&d[..n]);
    }
    let rpl = original_rpl(&setup, 77, &[1, 2, 3], Ramp::default(), 7);
    assert!(parse_original_rpl(&rpl).is_some(), "the whole file reads back");
    for n in (0..SNAPSHOT_LEN + 8).chain([rpl.len() - 1]) {
        let got = parse_original_rpl(&rpl[..n]);
        assert_eq!(got.is_some(), n >= SNAPSHOT_LEN + 4, "length {n}: only the length is validated");
    }
    // garbage of every size around the fixed header
    for n in [0, 1, 7, 11, 15, 16, 17, 40, 1000] {
        assert_eq!(ReplayFile::parse(&vec![0xA5; n]), None);
    }
}

#[test]
fn the_original_rpl_has_the_documented_shape() {
    // §6.1: 0x3E24 of setup, the final tick, 0x19000 of stream — 118 312 bytes, always
    let setup = ReplaySetup { track: "coastal".into(), car: "993".into(), sim: "993coupe36".into(), car_id: 154, paint: [1, 2, 3], laps: 3, opponents: 5, traffic: 2, cops: true, damage: false, backwards: true, mirror: false, seed: 4321, skill: 2, driver_name: "Kostya".into(), net: None, race_type: None, fegame_type: None, camera: None, ..Default::default() };
    let stream: Vec<u8> = (0..1000).map(|i| (i % 251 + 1) as u8).collect();
    let f = original_rpl(&setup, 12_345, &stream, Ramp { steer: true, gas: false, brake: true }, 11);
    assert_eq!(f.len(), RPL_LEN);
    assert_eq!(RPL_LEN, 118_312, "0x1CE28 — the note's decimal said 117 800");
    let at = |o: usize| u32::from_le_bytes(f[o..o + 4].try_into().unwrap());
    assert_eq!(at(snapshot::NUM_LAPS), 3);
    assert_eq!(at(snapshot::SKILL), 2);
    assert_eq!(at(snapshot::COPS), 1);
    assert_eq!(at(snapshot::TRAFFIC_DENSITY), 2);
    assert_eq!(at(snapshot::REVERSE), 1);
    assert_eq!(at(snapshot::MIRROR), 0);
    assert_eq!(at(snapshot::RAND_SEED), 4321);
    // the save patches REPLAY to 2 so a load lands in playback (§6.2)
    assert_eq!(at(snapshot::REPLAY), 2);
    assert_eq!(at(snapshot::NUMCARS), 11);
    let slot0 = |o: usize| at(snapshot::CARS + o);
    assert_eq!((slot0(snapshot::CAR_RAMPS), slot0(snapshot::CAR_RAMPG), slot0(snapshot::CAR_RAMPB)), (1, 0, 1));
    // a long name stays inside TRACK_NAME's 0x40 bytes, NUL included
    let long = ReplaySetup { track: "x".repeat(100), ..setup.clone() };
    let g = original_rpl(&long, 0, &[], Ramp::default(), 1);
    assert_eq!(g[snapshot::FE_PLAYER_FILENAME - 1], 0);
    assert_eq!(g[snapshot::FE_PLAYER_FILENAME - 2], b'x');
    assert_eq!(&f[snapshot::TRACK_NAME..snapshot::TRACK_NAME + 8], b"coastal\0");
    assert_eq!(at(SNAPSHOT_LEN), 12_345, "the final game tick sits between the block and the stream");
    assert_eq!(&f[SNAPSHOT_LEN + 4..SNAPSHOT_LEN + 4 + 1000], &stream[..]);
    // `.DRIVERNAME` (+0x17C, §16.2): the recording driver's name sits in the same slot 0 the
    // car's `.TYPE` does, so `Replay_begin`'s bulk restore hands both back together (§18.11)
    assert_eq!(&f[snapshot::CARS + snapshot::CAR_DRIVERNAME..snapshot::CARS + snapshot::CAR_DRIVERNAME + 7], b"Kostya\0");
    // and the port reads its own file back
    let (back, tick, s2) = parse_original_rpl(&f).expect("parse");
    assert_eq!(tick, 12_345);
    assert_eq!(back.track, "coastal");
    assert_eq!(back.car_id, 154, "the car's nfs5.car id comes back from the slot's .TYPE");
    assert_eq!((back.laps, back.opponents, back.traffic, back.cops, back.backwards, back.seed, back.skill), (3, 5, 2, true, true, 4321, 2));
    assert_eq!(back.driver_name, "Kostya");
    assert_eq!(&s2[..1000], &stream[..]);
    assert_eq!(parse_original_rpl(&f[..100]), None);
}

/// The bar's geometry, against 0x42DEF0's own arithmetic: seven cells of pitch 51 spanning
/// exactly the 327 the width formula computes, centred, thirty up from the bottom.
#[test]
fn the_replay_bar_is_seven_cells_of_pitch_fifty_one() {
    let (cells, frame) = control_bar(640.0, 480.0);
    // 8·21 − 21 + 0xB4 = 327, and 6·51 + 21 = 327: the width and the pitch agree
    let total = 6.0 * BAR_PITCH + BAR_CELL.0;
    assert_eq!(total, 327.0);
    assert_eq!(cells[0].0, 320.0 - 163.0, "centred with the signed halving: 327/2 is 163");
    assert_eq!(cells[0].1, 450.0);
    for i in 1..7 {
        assert_eq!(cells[i].0 - cells[i - 1].0, BAR_PITCH);
        assert_eq!(cells[i].1, cells[0].1);
    }
    assert_eq!(cells[6].0 + BAR_CELL.0 - cells[0].0, total, "the seven cells span the width");
    assert_eq!(frame, (cells[0].0 - 3.0, cells[0].1 - 3.0));
    // an odd width biases left rather than wrapping (both halvings truncate toward −∞ here
    // because both values are positive, which is what `cdq ; sub ; sar 1` does)
    let (odd, _) = control_bar(641.0, 480.0);
    assert_eq!(odd[0].0, 320.0 - 163.0);
}

/// And where a glyph sits inside its cell — `(21 − w)/2 + 1`, so the 16-wide speed glyphs sit
/// one in from the left edge and the 8-wide pause glyph six in.
#[test]
fn a_bar_glyph_is_centred_in_its_cell() {
    let cell = (100.0, 200.0);
    assert_eq!(cell_glyph_origin(cell, 21.0, 18.0), (101.0, 201.0), "a full-cell glyph just insets by one");
    assert_eq!(cell_glyph_origin(cell, 8.0, 9.0), (107.0, 205.0), "`paus`: (21−8)/2 = 6");
    assert_eq!(cell_glyph_origin(cell, 16.0, 13.0), (103.0, 203.0), "a speed step: (21−16)/2 = 2");
    // the seven cells' boxes are the ctor's, not the file's — `rest` is 11×9 here and 12×9 there
    assert_eq!(BAR[1].name, "rest");
    assert_eq!((BAR[1].box_w, BAR[1].box_h), (11.0, 9.0));
}


#[test]
fn every_human_records_its_own_block_and_the_blocks_interleave_in_hook_order() {
    // 0x4143F0 per player: two humans (race indices 1 and 3), 24 samples each. A block is flushed
    // when the player's own slot reaches 8, so the stream is p1 b0, p3 b0, p1 b1, p3 b1, ...
    let sample = |p: u8, n: u8| Packet { buttons: p, steer: n as i8, throttle: 0x10 + n, brake: p + n };
    let mut rec = Replay::new();
    for n in 0..24u8 {
        rec.record_player(1, sample(1, n), Ramp::default(), n as u64);
        rec.record_player(3, sample(3, n), Ramp { steer: n % 2 == 0, ..Ramp::default() }, n as u64);
    }
    let mut play = Replay::playing(rec.stream().to_vec(), 24);
    for n in 0..24u8 {
        assert_eq!(play.playback_player(1), sample(1, n), "player 1, sample {n}");
        assert_eq!(play.playback_player(3), sample(3, n), "player 3, sample {n}");
        assert_eq!(play.player_ramp(3).steer, n % 2 == 0, "the flags travel per player");
    }
    // and past the end both coast (0x4144B0's mode 3)
    assert_eq!(play.playback_player(1), Packet::default());
    assert_eq!(play.playback_player(3), Packet::default());
}

#[test]
fn a_network_race_carries_its_seats_and_its_traffic_through_the_file() {
    let net = NetSetup {
        local_index: 1,
        grid: Some(u32::MAX),
        seats: vec![
            NetSeat { race_index: 0, name: "HOST".into(), grid: Some(2), words: vec![(0x13D, vec![0x3939_3339, 0]), (0x225, vec![0xFF11_2233])] },
            NetSeat { race_index: 2, name: "THIRD".into(), grid: None, words: vec![] },
        ],
        traffic: vec![NetTraffic { model: "EAS10".into(), name: b"Bus".to_vec(), colour: 0xFF8C_8C90 }],
        camera0: Some(vec![0, 1, 2, 3]),
        own_words: vec![(0x13D, vec![0x3132_3334, 0]), (0x24F, vec![1])],
        fe_txt: vec![("time".into(), 1), ("weather".into(), 0)],
    };
    let setup = ReplaySetup { track: "coastal".into(), car: "993".into(), sim: "993turbo".into(), car_id: 154, paint: [1, 2, 3], laps: 1, opponents: 2, traffic: 1, cops: false, damage: true, backwards: false, mirror: false, seed: 8165, skill: 1, driver_name: "ANNA".into(), net: Some(net.clone()), race_type: None, fegame_type: None, camera: None, ..Default::default() };
    let f = ReplayFile { setup, final_tick: 640, stream: vec![0x41; 40] };
    let back = ReplayFile::parse(&f.write()).unwrap();
    assert_eq!(back, f);
    assert_eq!(back.setup.net.unwrap(), net);
}

/// The original-format `.rpl` of a network race holds one car-info record per human — each launch record at its
/// field of `slot·0x580 + 0xCA4` (§16.2) — the host's traffic after them, `FEGAME_TYPE` 3 and the recorded
/// machine's own race index at `[0x65741C]`.
#[test]
fn the_original_rpl_of_a_network_race_has_a_car_info_record_per_human() {
    let net = NetSetup {
        local_index: 1,
        grid: None,
        seats: vec![NetSeat { race_index: 0, name: "HOST".into(), grid: None, words: vec![(0x13D, vec![0x3939_3339, 0]), (0x225, vec![0xFF11_2233]), (0x24F, vec![1])] }],
        traffic: vec![NetTraffic { model: "sbus".into(), name: b"Bus".to_vec(), colour: 0xFF8C_8C90 }],
        camera0: None,
        own_words: vec![(0x13D, vec![0x3132_3334, 0]), (0x24A, vec![2])],
        fe_txt: vec![("time".into(), 1)],
    };
    let setup = ReplaySetup { track: "coastal".into(), car: "993".into(), sim: "993".into(), car_id: 154, paint: [0; 3], laps: 1, opponents: 1, traffic: 1, cops: false, damage: true, backwards: false, mirror: false, seed: 1, skill: 1, driver_name: "ANNA".into(), net: Some(net), race_type: None, fegame_type: None, camera: None, ..Default::default() };
    let f = original_rpl(&setup, 10, &[], Ramp::default(), 3);
    let u = |at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap());
    let slot = |i: usize| snapshot::CARS + i * snapshot::CAR_STRIDE;
    assert_eq!((u(snapshot::FEGAME_TYPE), u(snapshot::LOCAL_CAR), u(snapshot::NUMPLAYERRACECARS), u(snapshot::NUMCARS)), (3, 1, 2, 3));
    assert_eq!((u(snapshot::COMM_MODE), u(snapshot::COMMSPOSITIONAL)), (4, 0));
    assert_eq!(u(snapshot::TIME), 1);
    // the host at race index 0: `.FILENAME` +0x228 ("9339"), `.COLOUR` +0x10, `.TINYCAR` +0x518
    assert_eq!(&f[slot(0) + 0x228..slot(0) + 0x22C], b"9399");
    assert_eq!((u(slot(0) + 0x10), u(slot(0) + 0x518)), (0xFF11_2233, 1));
    // the recorded machine's own car at index 1: its record, then the driver's name
    assert_eq!(&f[slot(1) + 0x228..slot(1) + 0x22C], b"4321");
    assert_eq!(u(slot(1) + 0x328), 2);
    assert_eq!(&f[slot(1) + 0x17C..slot(1) + 0x180], b"ANNA");
    // the traffic car after the two humans: `.TYPE` 0xB, `.CLASS` 4, `.FILENAME`, `.COLOUR`
    assert_eq!((u(slot(2)), u(slot(2) + 8), u(slot(2) + 0x10)), (0xB, 4, 0xFF8C_8C90));
    assert_eq!(&f[slot(2) + 0x228..slot(2) + 0x22C], b"sbus");
    // nothing lands in the slots past the traffic
    assert!(f[slot(3)..slot(9)].iter().all(|b| *b == 0));
}

/// A port-written `.rpl` the original can play (PA-SRV, played live in the original): every racer slot has a `.CLASS`
/// (1 human, 2 AI), the `FECar` constructor's sliders when the record has none, and the model / sim names the loader
/// takes. Without them the original's racer list was empty (0x42448D) or a racer's position went NaN on tick 4.
#[test]
fn a_port_written_rpl_has_the_words_the_originals_loader_needs() {
    let car = |id: u16, setup: Option<[f32; 17]>| CarRecord { car_id: id, paint: [1, 2, 3], name: "X".into(), grid: None, decal: -1, personality: 0, difficulty: 1.0, skill: None, parts: None, part_damage: vec![], damage: [0.0; 10], setup, livery: None };
    let setup = ReplaySetup {
        track: "alps".into(),
        car: "993".into(),
        sim: "993cabrio36".into(),
        car_id: 153,
        opponents: 1,
        player: Some(car(153, Some([50.0, 50.0, 50.0, 0.0, 0.0, 0.0, 1.0, 35.0, 35.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]))),
        opponent_cars: Some(vec![car(30, None)]),
        ..Default::default()
    };
    let f = original_rpl_named(&setup, 9, &[1], Ramp::default(), 2, &|id| (id == 30).then(|| ("911".to_string(), "911sim".to_string())));
    let word = |slot: usize, at: usize| u32::from_le_bytes(f[snapshot::CARS + slot * snapshot::CAR_STRIDE + at..][..4].try_into().unwrap());
    assert_eq!((word(0, 8), word(1, 8)), (1, 2));
    // the player's own sliders stand; the opponent's are the constructor's (50 / 50 / 50, shock 1.0, 30 psi)
    assert_eq!((word(0, 0x13C), word(1, 0x13C)), (35 << 16, 30 << 16));
    assert_eq!((word(1, 0x114), word(1, 0x11C), word(1, 0x134), word(1, 0x130)), (50 << 16, 50 << 16, 1 << 16, 1 << 16));
    let text = |slot: usize, at: usize| -> Vec<u8> { f[snapshot::CARS + slot * snapshot::CAR_STRIDE + at..][..16].iter().copied().take_while(|b| *b != 0).collect() };
    assert_eq!((text(0, 0x228), text(0, 0x268)), (b"993".to_vec(), b"993cabrio36".to_vec()));
    assert_eq!((text(1, 0x228), text(1, 0x268)), (b"911".to_vec(), b"911sim".to_vec()));
    // an original `.rpl` names the car for the loader when its `.TYPE` is no catalogue id
    assert_eq!(parse_original_rpl(&f).unwrap().0.file_car, Some(("993".to_string(), "993cabrio36".to_string())));
}

/// An add-on car under a donor's id: the `.rpl` carries the car's own slot fields (0x4EEDA0) and dial words
/// (0x4EB710), and reading them back over the donor's record gives the recorded car, as the original's playback
/// builds it from the restored block alone.
#[test]
fn an_rpl_carries_the_race_cars_own_fields_over_its_donors_id() {
    use nfs_formats::fedata::{parse_car_catalog, DialSpec, CAR_RECORD_SIZE};
    let blank = || parse_car_catalog(&[0u8; CAR_RECORD_SIZE]).unwrap().pop().unwrap();
    let dial = |s: i16| DialSpec { style: s, total_units: 10 * s, needle_style: s + 1, start_deg: -s, deg_per_unit_x1000: 100 * s, needle_pivot: s + 2 };
    let mut modcar = blank();
    modcar.id = 128;
    (modcar.model, modcar.sim, modcar.sim_family, modcar.sound_set) = ("914-6GT".into(), "914-6GT".into(), "914GT".into(), "sd914".into());
    modcar.variant = 3;
    modcar.dash = [-0.37, 0.09, -0.34, 0.08];
    (modcar.dial_kmh, modcar.dial_mph, modcar.dial_tach) = (dial(4), dial(5), dial(6));
    let setup = ReplaySetup { track: "alps".into(), car: "914-6GT".into(), sim: "914-6GT".into(), car_id: 128, ..Default::default() };
    let mut donor = blank();
    donor.id = 128;
    (donor.model, donor.sim, donor.sim_family, donor.sound_set) = ("914_6".into(), "914-6".into(), "914".into(), "sd3a".into());
    (donor.dial_kmh, donor.dial_mph, donor.dial_tach) = (dial(1), dial(2), dial(3));
    for mph in [false, true] {
        let rc = RplCar::from_record(&modcar, mph);
        let f = original_rpl_car(&setup, 9, &[1], Ramp::default(), 1, &|_| None, Some(&rc));
        let back = rpl_car(&f).expect("the slot's fields read back");
        assert_eq!(back, rc);
        let mut got = donor.clone();
        back.apply(&mut got);
        assert_eq!((got.model.as_str(), got.sim.as_str(), got.sim_family.as_str(), got.sound_set.as_str()), ("914-6GT", "914-6GT", "914GT", "sd914"));
        assert_eq!((got.variant, got.dash), (3, modcar.dash));
        assert_eq!(got.dial_tach, modcar.dial_tach, "the tach group, its needle style and pivot included");
        let (g, m) = if mph { (got.dial_mph, modcar.dial_mph) } else { (got.dial_kmh, modcar.dial_kmh) };
        assert_eq!((g.style, g.total_units, g.start_deg, g.deg_per_unit_x1000), (m.style, m.total_units, m.start_deg, m.deg_per_unit_x1000));
        // `SPEEDUNITS` comes back with the block (0x413DB6…0x413DCF): the playback's HUD units are the recording's
        assert_eq!(parse_original_rpl(&f).map(|(s, _, _)| s.speed_units), Some(Some(u32::from(mph))));
        // the Display globals come back with it (0x657DB8…0x657DF0): layout 3, the box off; `SPEEDUNITS` is the car's
        let mut disp = [0u32; DISPLAY_COUNT];
        (disp[DISPLAY_SCREENLAYOUT], disp[DISPLAY_TRANSLUCENCY], disp[8], disp[14]) = (2, 1, 3, 1);
        let f = original_rpl_car(&ReplaySetup { display: Some(disp), ..setup.clone() }, 9, &[1], Ramp::default(), 1, &|_| None, Some(&rc));
        assert_eq!((bytes::read_u32(&f, 0x657DB8 - 0x6573E8), bytes::read_u32(&f, 0x657DE4 - 0x6573E8)), (2, 1), "SCREENLAYOUT / TRANSLUCENCY at their block offsets");
        disp[DISPLAY_SPEEDUNITS] = u32::from(mph);
        assert_eq!(parse_original_rpl(&f).map(|(s, _, _)| s.display), Some(Some(disp)));
    }
    // a file without the fields (the port's before them): only `.FILENAME` / `.SPECNAME` stand, and no units
    let old = original_rpl(&setup, 9, &[1], Ramp::default(), 1);
    assert_eq!(rpl_car(&old), None);
    assert_eq!(parse_original_rpl(&old).map(|(s, _, _)| s.speed_units), Some(None));
    assert_eq!(parse_original_rpl(&old).map(|(s, _, _)| s.display), Some(None), "nor Display globals");
}

/// `.CABRIODOWN` (slot +0x50C) and `.PASSENGER` (slot +0x520) come back with the block `Replay_begin` 0x413CF0
/// restores: through the port's file (tag 6) and the original's `.rpl`; a file without them reads `None`.
#[test]
fn the_roof_and_the_passenger_words_round_trip_through_both_files() {
    use nfs_formats::fedata::{parse_car_catalog, CAR_RECORD_SIZE};
    let base = ReplaySetup { track: "coastal".into(), car: "boxster".into(), sim: "boxster".into(), car_id: 161, ..Default::default() };
    let setup = ReplaySetup { cabrio_down: Some(1), passenger: Some(1), ..base.clone() };
    let f = ReplayFile { setup: setup.clone(), final_tick: 5, stream: vec![1] };
    let back = ReplayFile::parse(&f.write()).unwrap().setup;
    assert_eq!((back.cabrio_down, back.passenger), (Some(1), Some(1)));
    let old = ReplayFile { setup: base.clone(), final_tick: 5, stream: vec![1] };
    let back = ReplayFile::parse(&old.write()).unwrap().setup;
    assert_eq!((back.cabrio_down, back.passenger), (None, None));
    // the original's `.rpl`: the player's slot's two words, read with the slot's launch fields
    let mut rec = parse_car_catalog(&[0u8; CAR_RECORD_SIZE]).unwrap().pop().unwrap();
    (rec.model, rec.sim, rec.sound_set) = ("boxster".into(), "boxster".into(), "sd3a".into());
    let rc = RplCar::from_record(&rec, false);
    let rpl = original_rpl_car(&setup, 9, &[1], Ramp::default(), 1, &|_| None, Some(&rc));
    assert_eq!((bytes::read_u32(&rpl, 0xCA4 + 0x50C), bytes::read_u32(&rpl, 0xCA4 + 0x520)), (1, 1));
    let (back, _, _) = parse_original_rpl(&rpl).unwrap();
    assert_eq!((back.cabrio_down, back.passenger), (Some(1), Some(1)));
    let (back, _, _) = parse_original_rpl(&original_rpl(&base, 9, &[1], Ramp::default(), 1)).unwrap();
    assert_eq!((back.cabrio_down, back.passenger), (None, None), "no slot fields: the session's");
}
