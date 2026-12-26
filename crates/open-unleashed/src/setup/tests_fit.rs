//! Every drawn text lies inside a panel, in the settled screens and in the frames of the transitions between them (no window, no GPU).

use super::anim::Anim;
use super::font::Fonts;
use super::gpu::Vertex;
use super::model::{Btn, Input, Lang, Model, Msg, Screen};
use super::tests::run_to;
use super::view::build;

/// Every glyph of `verts` that is visible sits inside some visible solid rectangle (a panel, a button, a banner), except the header above.
fn check(verts: &[Vertex], h: f32, what: &str) {
    let solid = Fonts::solid_uv();
    let (mut rects, mut glyphs) = (Vec::new(), Vec::new());
    for q in verts.chunks(6) {
        // a glyph too faint to see is not checked; a panel counts however faint (a button's tint is 12 %)
        if q[0].uv != solid && q[0].color[3] < 0.03 {
            continue;
        }
        let xs = q.iter().map(|v| v.pos[0]);
        let ys = q.iter().map(|v| v.pos[1]);
        let b = (xs.clone().fold(f32::MAX, f32::min), ys.clone().fold(f32::MAX, f32::min), xs.fold(f32::MIN, f32::max), ys.fold(f32::MIN, f32::max));
        if q[0].uv == solid {
            rects.push(b)
        } else {
            glyphs.push(b)
        }
    }
    // below the header; the line of the install path on the home screen stands on the ground, in no panel
    let (header, ground) = (0.14 * h, 0.95 * h);
    for g in glyphs.iter().filter(|g| (g.1 + g.3) / 2.0 > header && (g.1 + g.3) / 2.0 < ground) {
        let inside = rects.iter().any(|r| g.0 >= r.0 - 1.0 && g.2 <= r.2 + 1.0 && g.1 >= r.1 - 1.0 && g.3 <= r.3 + 1.0);
        assert!(inside, "{what}: glyph {g:?} outside every panel");
    }
}

fn progress(done: u64) -> nfs_transfer::Progress {
    nfs_transfer::Progress {
        phase: nfs_transfer::Phase::Copying,
        files_done: 5,
        files_total: 9,
        bytes_done: done,
        bytes_total: 500 << 20,
        current: Some("GameData/Track/Alps/ALPS_TEXTURES_LONG_NAME.FSH".into()),
        bytes_per_sec: 1e7,
    }
}

#[test]
fn every_drawn_text_lies_inside_a_panel_for_any_number_of_addresses() {
    for lang in [Lang::En, Lang::Ru] {
        for (w, h) in [(1920.0f32, 1080.0f32), (2400.0, 1080.0), (1280.0, 720.0), (800.0, 1280.0)] {
            for n in [1usize, 2, 3, 8, 30] {
                for with_progress in [false, true] {
                    let mut m = Model::new(lang, true, true, true, "/data/game".into());
                    m.press(Btn::Receive);
                    m.message(Msg::Listening { port: 9460, code: "4817".into(), addrs: (0..n).map(|i| format!("10.8.0.{i}:9460")).collect(), announced: true });
                    if with_progress {
                        m.message(Msg::SenderConnected("Workshop-Desktop-PC-2.local".into()));
                        m.message(Msg::Progress(progress(100 << 20)));
                    }
                    assert_eq!(m.screen, Screen::Receive);
                    let mut fonts = Fonts::new();
                    let mut anim = Anim::new(1.0);
                    let frame = run_to(&mut m, &mut fonts, &mut anim, w, h, 0.0, 1.5);
                    check(&frame.verts, h, &format!("{lang:?} {w}x{h} {n} addresses, progress {with_progress}"));
                }
            }
        }
    }
}

/// The frames of a whole run, one by one: the glyphs stay inside their panels while screens enter and leave, while the addresses and
/// the banner ease their heights, and while the placeholders turn into content.
#[test]
fn the_frames_of_the_transitions_keep_every_text_inside_its_panel() {
    for lang in [Lang::En, Lang::Ru] {
        for (w, h) in [(1920.0f32, 1080.0f32), (1280.0, 720.0), (800.0, 1280.0)] {
            let mut m = Model::new(lang, true, true, true, "/data/game".into());
            let mut fonts = Fonts::new();
            let mut anim = Anim::new(1.0);
            let mut t = 0.0f32;
            let mut seen = 0;
            let mut stage = |m: &mut Model, fonts: &mut Fonts, anim: &mut Anim, t: &mut f32, secs: f32, what: &str| {
                let steps = (secs * 60.0) as u32;
                for i in 0..steps {
                    let f = build(m, fonts, anim, w, h, *t);
                    *t += 1.0 / 60.0;
                    if i % 3 == 0 {
                        check(&f.verts, h, &format!("{lang:?} {w}x{h} {what} frame {i}"));
                        seen += 1;
                    }
                }
            };
            stage(&mut m, &mut fonts, &mut anim, &mut t, 0.6, "home");
            m.press(Btn::Receive);
            stage(&mut m, &mut fonts, &mut anim, &mut t, 0.9, "receive, starting");
            m.message(Msg::Listening { port: 9460, code: "4817".into(), addrs: vec!["192.168.1.34:9460".into(), "10.8.0.2:9460".into(), "172.16.0.9:9460".into()], announced: true });
            stage(&mut m, &mut fonts, &mut anim, &mut t, 0.8, "receive, listening");
            m.message(Msg::SenderConnected("Workshop-Desktop-PC-2.local".into()));
            stage(&mut m, &mut fonts, &mut anim, &mut t, 0.5, "receive, connected");
            m.message(Msg::Progress(progress(100 << 20)));
            stage(&mut m, &mut fonts, &mut anim, &mut t, 0.5, "receive, progress");
            m.message(Msg::TransferFailed(super::model::Fail::Timeout));
            stage(&mut m, &mut fonts, &mut anim, &mut t, 0.7, "receive, notice");
            m.input(Input::Activate);
            stage(&mut m, &mut fonts, &mut anim, &mut t, 0.6, "home again");
            m.message(Msg::Installed { files: 3, bytes: 9 << 20, variant: Some("retail") });
            stage(&mut m, &mut fonts, &mut anim, &mut t, 1.0, "done");
            assert!(seen > 40);
        }
    }
}
