//! The screen's motion: nothing jumps (places stay, numbers sit in fixed columns), idle screens do not redraw, and "remove animations"
//! makes everything instant (no window, no GPU).

use super::anim::Anim;
use super::font::Fonts;
use super::model::{Btn, Lang, Model, Msg, Screen};
use super::tests::run_to;
use super::view::{Frame, Run, build};
use nfs_transfer::{Phase, Progress};

fn receiving(lang: Lang) -> Model {
    let mut m = Model::new(lang, true, true, true, "/data/game".into());
    m.device = "Living room TV".into();
    m.press(Btn::Receive);
    m.message(Msg::Listening { port: 9460, code: "4817".into(), addrs: vec!["192.168.1.34:9460".into(), "10.8.0.2:9460".into()], announced: true });
    m.message(Msg::SenderConnected("Desktop-PC".into()));
    m
}

fn progress(frac: f64, mb_per_s: f64, secs_left: f64) -> Progress {
    let rate = mb_per_s * 1048576.0;
    let left = (rate * secs_left) as u64;
    let done = (left as f64 * frac / (1.0 - frac).max(0.05)) as u64;
    Progress { phase: Phase::Copying, files_done: 1, files_total: 9, bytes_done: done, bytes_total: done + left, current: Some("GameData/Cars/993/car.viv".into()), bytes_per_sec: rate }
}

fn first<'a>(runs: &'a [Run], tag: &str) -> Option<&'a Run> {
    runs.iter().find(|r| r.tag == tag)
}

/// The columns of the numbers and the rectangles of the panels and buttons are the same for every value the progress takes: the
/// speed (0.5 / 18 / 120 MB/s), the time left (3 s / 16 s / 1 h 5 min), the fill (0 .. 100 %).
#[test]
fn numbers_changing_never_move_anything() {
    for lang in [Lang::En, Lang::Ru] {
        for (w, h) in [(1920.0f32, 1080.0f32), (1280.0, 720.0), (800.0, 1280.0)] {
            let mut m = receiving(lang);
            m.message(Msg::Progress(progress(0.5, 18.0, 16.0)));
            let (mut fonts, mut anim) = (Fonts::new(), Anim::new(1.0));
            let mut t = 0.0;
            let base: Frame = run_to(&mut m, &mut fonts, &mut anim, w, h, t, 1.5);
            t += 1.5;
            let base_buttons = m.buttons.clone();
            let tags = ["recv", "speed", "left", "pct", "file", "addr", "digit"];
            let mut combos = 0;
            for rate in [0.5, 18.0, 120.0] {
                for secs in [3.0, 16.0, 3900.0] {
                    for i in 0..=10 {
                        let frac = i as f64 / 10.0;
                        m.message(Msg::Progress(progress(frac.min(0.99), rate, secs)));
                        let f = build(&mut m, &mut fonts, &mut anim, w, h, t);
                        t += 1.0 / 30.0;
                        assert_eq!(f.rects, base.rects, "{lang:?} {w}x{h}: the panels moved at {frac} / {rate} MB/s / {secs} s");
                        assert_eq!(m.buttons, base_buttons, "{lang:?} {w}x{h}: a button moved");
                        for tag in tags {
                            let (a, b) = (first(&base.runs, tag), first(&f.runs, tag));
                            assert_eq!(a.map(|r| (r.x, r.y)), b.map(|r| (r.x, r.y)), "{lang:?} {w}x{h}: the run {tag:?} moved at {frac} / {rate} MB/s / {secs} s");
                        }
                        // every run of a tag sits where the base's runs of that tag sit (the addresses and digits are several)
                        for r in f.runs.iter().filter(|r| tags.contains(&r.tag)) {
                            assert!(base.runs.iter().any(|b| b.tag == r.tag && b.x == r.x && b.y == r.y), "{lang:?} {w}x{h}: {:?} {:?} at ({}, {}) is not where it was", r.tag, r.text, r.x, r.y);
                        }
                        combos += 1;
                    }
                }
            }
            assert_eq!(combos, 99);
        }
    }
}

/// A value never outgrows the cell it stands in (the cell is as wide as the widest value), whatever the numbers: the cells are 16, 10 and
/// 8 characters, the percent 5 (it has 4 at most).
#[test]
fn every_value_fits_its_cell() {
    let cap = |tag: &str| match tag {
        "recv" => 16,
        "speed" => 10,
        "left" => 8,
        "pct" => 5,
        _ => usize::MAX,
    };
    for lang in [Lang::En, Lang::Ru] {
        let mut m = receiving(lang);
        let (mut fonts, mut anim) = (Fonts::new(), Anim::new(1.0));
        let mut t = 0.0;
        let mut worst: std::collections::HashMap<&'static str, usize> = Default::default();
        let mut cases = vec![];
        for rate in [0.5, 18.0, 120.0, 4000.0, 90000.0] {
            for secs in [3.0, 16.0, 3900.0, 359000.0] {
                for i in 0..=10 {
                    cases.push((rate, secs, i as f64 / 10.0));
                }
            }
        }
        for (rate, secs, frac) in cases {
            m.message(Msg::Progress(progress(frac.min(0.99), rate, secs)));
            let f = build(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, t);
            t += 0.05;
            for r in &f.runs {
                let n = r.text.chars().count();
                assert!(n <= cap(r.tag), "{lang:?} {}: {:?} has {n} characters, its cell {}", r.tag, r.text, cap(r.tag));
                let w = worst.entry(r.tag).or_default();
                *w = (*w).max(n);
            }
        }
        assert!(worst.get("recv").copied().unwrap_or(0) >= 10, "the received cell was exercised: {worst:?}");
    }
}

/// The places of the receive screen's persistent elements through a whole run: the status panel, the hint / progress slot, the button.
#[test]
fn the_receive_screen_keeps_its_places_from_start_to_progress() {
    for lang in [Lang::En, Lang::Ru] {
        let (w, h) = (1920.0f32, 1080.0f32);
        let mut m = Model::new(lang, true, true, true, "/data/game".into());
        m.device = "Living room TV".into();
        let (mut fonts, mut anim) = (Fonts::new(), Anim::new(1.0));
        m.press(Btn::Receive);
        let mut t = 0.0;
        let mut seen: Vec<Vec<[f32; 4]>> = Vec::new();
        let mut buttons = Vec::new();
        let mut step = |m: &mut Model, secs: f32, fonts: &mut Fonts, anim: &mut Anim, t: &mut f32| {
            for _ in 0..(secs * 60.0) as u32 {
                let f = build(m, fonts, anim, w, h, *t);
                *t += 1.0 / 60.0;
                // the left panel, the status panel and the slot: the first three panels of the body
                seen.push(f.rects.iter().take(3).copied().collect());
                buttons.push(m.buttons.clone());
            }
        };
        step(&mut m, 0.8, &mut fonts, &mut anim, &mut t);
        m.message(Msg::Listening { port: 9460, code: "4817".into(), addrs: vec!["192.168.1.34:9460".into(), "10.8.0.2:9460".into()], announced: true });
        step(&mut m, 0.8, &mut fonts, &mut anim, &mut t);
        m.message(Msg::SenderConnected("Desktop-PC".into()));
        step(&mut m, 0.6, &mut fonts, &mut anim, &mut t);
        m.message(Msg::Progress(progress(0.3, 18.0, 16.0)));
        step(&mut m, 0.6, &mut fonts, &mut anim, &mut t);
        m.message(Msg::TransferFailed(super::model::Fail::Timeout));
        step(&mut m, 0.6, &mut fonts, &mut anim, &mut t);
        // the status panel and the slot (panels 2 and 3) never move or change size; the buttons never move
        let ok = |i: usize| seen.iter().filter(|s| s.len() == 3).map(move |s| s[i]).collect::<Vec<_>>();
        for i in [1, 2] {
            let v = ok(i);
            assert!(v.windows(2).all(|p| p[0] == p[1]), "{lang:?}: panel {i} moved or changed size: {:?}", v.first().zip(v.last()));
        }
        let b0 = buttons.iter().find(|b| !b.is_empty()).unwrap().clone();
        assert!(buttons.iter().all(|b| b.is_empty() || *b == b0), "{lang:?}: the button moved");
        // the left panel keeps its place and width (its height follows the address lines, smoothly)
        let left = ok(0);
        assert!(left.windows(2).all(|p| p[0] == p[1]), "{lang:?}: the left panel moved or changed its height");
    }
}

#[test]
fn an_idle_screen_stops_asking_for_frames_and_a_waiting_one_keeps_moving() {
    let (mut fonts, mut anim) = (Fonts::new(), Anim::new(1.0));
    let mut m = Model::new(Lang::En, true, true, true, "/data/game".into());
    run_to(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 0.0, 2.0);
    assert!(!anim.busy(), "the home screen is still");
    m.press(Btn::Receive);
    run_to(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 2.0, 2.0);
    assert!(anim.busy(), "waiting for a sender animates");
    // a focus move wakes it, and it settles again
    let (mut fonts, mut anim) = (Fonts::new(), Anim::new(1.0));
    let mut m = Model::new(Lang::En, true, true, true, "/data/game".into());
    run_to(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 0.0, 1.5);
    m.input(super::model::Input::Nav(super::model::Dir::Down));
    build(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 1.5);
    let f = build(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 1.52);
    assert!(anim.busy(), "the ring is gliding");
    let _ = f;
    run_to(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 1.52, 1.0);
    assert!(!anim.busy(), "the ring arrived");
}

#[test]
fn with_animations_removed_everything_is_instant_and_the_numbers_stay_live() {
    let (mut fonts, mut anim) = (Fonts::new(), Anim::new(0.0));
    let mut m = receiving(Lang::En);
    m.message(Msg::Progress(progress(0.4, 18.0, 16.0)));
    let f = build(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 0.0);
    // nothing is left running: no transition, no shimmer
    assert!(!anim.busy());
    assert!(first(&f.runs, "pct").is_some() && first(&f.runs, "left").is_some());
    let f2 = build(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 0.016);
    assert_eq!(f.verts.len(), f2.verts.len());
    m.message(Msg::Progress(progress(0.6, 18.0, 16.0)));
    let f3 = build(&mut m, &mut fonts, &mut anim, 1920.0, 1080.0, 0.032);
    let pct = |f: &Frame| first(&f.runs, "pct").unwrap().text.trim().to_string();
    assert_ne!(pct(&f2), pct(&f3), "the numbers follow the transfer at once");
    assert_eq!(m.screen, Screen::Receive);
}

#[test]
fn the_screen_enters_and_the_old_one_leaves_in_the_time_given() {
    let (mut fonts, mut anim) = (Fonts::new(), Anim::new(1.0));
    let mut m = Model::new(Lang::En, true, true, true, "/data/game".into());
    run_to(&mut m, &mut fonts, &mut anim, 1280.0, 720.0, 0.0, 1.0);
    m.press(Btn::Receive);
    build(&mut m, &mut fonts, &mut anim, 1280.0, 720.0, 1.0);
    assert!(!anim.leaving.is_empty(), "the old screen is kept to fade out");
    build(&mut m, &mut fonts, &mut anim, 1280.0, 720.0, 1.1);
    assert!(!anim.leaving.is_empty(), "still fading at 0.1 s");
    build(&mut m, &mut fonts, &mut anim, 1280.0, 720.0, 1.4);
    assert!(anim.leaving.is_empty(), "gone by 0.4 s");
    // the new screen's elements arrive one after another: more is drawn at 0.5 s than at 0.1 s
    let (mut fonts2, mut anim2) = (Fonts::new(), Anim::new(1.0));
    let mut m2 = Model::new(Lang::En, true, true, true, "/data/game".into());
    m2.press(Btn::Receive);
    let opaque = |f: &Frame| f.verts.iter().filter(|q| q.color[3] > 0.95).count();
    let early = build(&mut m2, &mut fonts2, &mut anim2, 1280.0, 720.0, 0.0);
    let early = opaque(&early);
    let late = opaque(&run_to(&mut m2, &mut fonts2, &mut anim2, 1280.0, 720.0, 0.0, 0.8));
    assert!(late > early, "the elements arrive: {early} opaque quads at once, {late} when they are in");
}

/// The same panels in every state of a screen, settled: the left panel of the receive screen is as tall with no address yet as with
/// three or five, the status panel and the slot as tall waiting as receiving, the import panel as tall reading as copying.
#[test]
fn the_panels_are_the_same_in_every_state_of_a_screen() {
    for lang in [Lang::En, Lang::Ru] {
        for (w, h) in [(1920.0f32, 1080.0f32), (1280.0, 720.0), (800.0, 1280.0)] {
            let settle = |m: &mut Model| -> Frame {
                let (mut fonts, mut anim) = (Fonts::new(), Anim::new(1.0));
                run_to(m, &mut fonts, &mut anim, w, h, 0.0, 1.5)
            };
            let addrs = |n: usize| (0..n).map(|i| format!("192.168.1.{}:9460", 30 + i)).collect::<Vec<_>>();
            let listening = |m: &mut Model, n: usize| m.message(Msg::Listening { port: 9460, code: "4817".into(), addrs: addrs(n), announced: n % 2 == 1 });
            let mut states: Vec<(String, Vec<[f32; 4]>, Vec<(Btn, [f32; 4])>)> = Vec::new();
            let mut record = |name: &str, m: &mut Model| {
                let f = settle(m);
                states.push((name.to_string(), f.rects.iter().take(3).copied().collect(), m.buttons.clone()));
            };
            let fresh = || {
                let mut m = Model::new(lang, true, true, true, "/data/game".into());
                m.device = "Living room TV".into();
                m.press(Btn::Receive);
                m
            };
            let mut m = fresh();
            record("starting", &mut m);
            for n in [0, 1, 2, 3, 5, 12] {
                let mut m = fresh();
                listening(&mut m, n);
                record(&format!("listening, {n} addresses"), &mut m);
            }
            let mut m = fresh();
            listening(&mut m, 2);
            m.message(Msg::SenderConnected("Desktop-PC".into()));
            record("connected", &mut m);
            m.message(Msg::Progress(progress(0.3, 18.0, 16.0)));
            record("receiving", &mut m);
            m.message(Msg::TransferFailed(super::model::Fail::Timeout));
            record("failed (banner)", &mut m);
            let first = states[0].clone();
            for st in &states {
                assert_eq!(st.1, first.1, "{lang:?} {w}x{h}: the panels of {:?} differ from those of {:?}", st.0, first.0);
                assert_eq!(st.2, first.2, "{lang:?} {w}x{h}: the button of {:?} moved", st.0);
            }
            // the import screen: waiting for the file, then copying
            let imp = |with: bool| {
                let mut m = Model::new(lang, true, true, true, "/data/game".into());
                m.message(Msg::Picked("/tmp/g".into(), None));
                if with {
                    m.message(Msg::Progress(progress(0.4, 18.0, 16.0)));
                }
                assert_eq!(m.screen, Screen::Import);
                let f = settle(&mut m);
                (f.rects.iter().take(1).copied().collect::<Vec<_>>(), m.buttons.clone())
            };
            assert_eq!(imp(false), imp(true), "{lang:?} {w}x{h}: the import panel or its button changed with the state");
            // the home screen: with a banner (error, pick in progress) and without
            let home = |what: u8| {
                let mut m = Model::new(lang, true, true, true, "/data/game".into());
                match what {
                    1 => m.message(Msg::Failed(super::model::Fail::Invalid("x".repeat(120)))),
                    2 => m.press(Btn::PickFolder),
                    _ => {}
                }
                let f = settle(&mut m);
                (f.rects.iter().take(1).copied().collect::<Vec<_>>(), m.buttons.clone())
            };
            assert_eq!(home(0), home(1), "{lang:?} {w}x{h}: the home screen moved for a banner");
            assert_eq!(home(0), home(2), "{lang:?} {w}x{h}: the home screen moved for a pick in progress");
        }
    }
}
