//! Tests of the setup screen's text and layout (no window, no GPU).

use super::anim::Anim;
use super::font::{ATLAS, EMBLEM, Face, Fonts};
use super::model::{Btn, Fail, Lang, Model, Msg};
use super::view::{Frame, build};

pub(super) const FACES: [Face; 7] = [Face::Body, Face::Head, Face::BodyRu, Face::HeadRu, Face::Wordmark, Face::Mono, Face::Label];

/// Builds the frames from time 0 to `secs` at 60 Hz (so the eased values are where a run would have them) and returns the last.
pub(super) fn run_to(m: &mut Model, fonts: &mut Fonts, anim: &mut Anim, w: f32, h: f32, from: f32, secs: f32) -> Frame {
    let steps = (secs * 60.0).round() as u32;
    let mut f = build(m, fonts, anim, w, h, from);
    for i in 1..=steps {
        f = build(m, fonts, anim, w, h, from + i as f32 / 60.0);
    }
    f
}

#[test]
fn every_face_has_latin_and_cyrillic_and_wrapping_fits() {
    let mut f = Fonts::new();
    for face in FACES {
        for c in "Aa09ёЁжЯя%/:.…()-«»".chars() {
            assert!(f.glyph(c, 32, face).advance > 0.0, "{c} {face:?}");
        }
        // every letter of the Russian alphabet has a bitmap (Archivo lacks them: the fallback must supply them)
        for c in ('А'..='я').chain(['ё', 'Ё']) {
            assert!(f.glyph(c, 32, face).w > 0, "{c} {face:?} has no bitmap");
        }
    }
    let lines = f.wrap("Недостаточно свободного места на устройстве, освободите его", 32, Face::BodyRu, 400.0);
    assert!(lines.len() > 1 && lines.iter().all(|l| f.width(l, 32, Face::BodyRu) <= 400.0));
    let cut = f.fit_middle("GameData/Track/Alps/ALPS_TEXTURES_LONG_NAME.FSH", 26, Face::Mono, 300.0);
    assert!(cut.contains('\u{2026}') && f.width(&cut, 26, Face::Mono) <= 300.0);
}

#[test]
fn a_run_with_cyrillic_is_set_in_one_face_latin_words_included() {
    let f = Fonts::new();
    assert_eq!(Face::Body.for_text("Need for Speed"), Face::Body);
    assert_eq!(Face::Body.for_text("Нужна копия Need for Speed: ZIP, ISO"), Face::BodyRu);
    assert_eq!(Face::Head.for_text("ПРИЁМ ПО СЕТИ"), Face::HeadRu);
    assert_eq!(Face::Mono.for_text("Приём"), Face::Mono);
    // the Latin letters of the Russian face are Montserrat's, not Archivo's
    assert!((f.advance('W', 40, Face::BodyRu) - f.advance('W', 40, Face::Body)).abs() > 0.5);
    assert!((f.advance('Ж', 40, Face::BodyRu) - f.advance('Ж', 40, Face::Body)).abs() < 0.01, "Cyrillic is Montserrat's in both");
}

#[test]
fn the_labels_are_tracked_out_and_the_mono_is_monospaced() {
    let f = Fonts::new();
    assert!(f.advance('A', 30, Face::Label) > f.advance('A', 30, Face::Mono), "labels carry letter spacing");
    assert!((f.advance('i', 30, Face::Mono) - f.advance('W', 30, Face::Mono)).abs() < 0.01);
    for c in "0123456789".chars() {
        assert!((f.advance(c, 30, Face::Mono) - f.advance('0', 30, Face::Mono)).abs() < 0.01, "digit {c}");
    }
}

#[test]
fn a_full_atlas_starts_over_without_losing_the_solid_block_or_the_emblem() {
    let mut f = Fonts::new();
    let sum = |f: &Fonts| -> u64 { (0..EMBLEM).flat_map(|y| (0..EMBLEM).map(move |x| (x, y))).map(|(x, y)| u64::from(f.texel(x, ATLAS - EMBLEM + y)[3])).sum() };
    let emblem_sum = sum(&f);
    assert!(emblem_sum > 0, "the emblem is in the atlas");
    for px in 20..80u16 {
        for c in "АБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯабвгдежзийклмнопрстуфхцчшщъыьэюяABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz".chars() {
            f.glyph(c, px, FACES[(px as usize) % FACES.len()]);
        }
    }
    assert_eq!(f.texel(0, 0), [255; 4]);
    assert_eq!(f.texel(1, 1), [255; 4]);
    assert_eq!(emblem_sum, sum(&f));
}

#[test]
fn every_screen_lays_out_in_both_languages_and_sizes_with_buttons_inside_the_window() {
    for lang in [Lang::En, Lang::Ru] {
        for (w, h) in [(1920.0, 1080.0), (2400.0, 1080.0), (1280.0, 720.0), (800.0, 1280.0)] {
            for state in 0..6 {
                let mut m = Model::new(lang, true, true, true, "/data/game".into());
                match state {
                    1 => m.message(Msg::Failed(Fail::Invalid("x".repeat(300)))),
                    2 => m.press(Btn::Receive),
                    3 => {
                        m.press(Btn::Receive);
                        m.message(Msg::Listening { port: 9460, code: "0042".into(), addrs: vec!["192.168.100.200:9460".into(); 3], announced: false });
                    }
                    4 => m.message(Msg::Installed { files: 2, bytes: 3 << 20, variant: Some("retail") }),
                    5 => m.dropped("/a.zip".into()),
                    _ => {}
                }
                let mut fonts = Fonts::new();
                let mut anim = Anim::new(1.0);
                let frame = run_to(&mut m, &mut fonts, &mut anim, w, h, 0.0, 0.5);
                assert!(!frame.verts.is_empty() && frame.verts.len() % 3 == 0);
                assert_eq!(m.buttons.len(), m.wanted_buttons().len());
                for (_, r) in &m.buttons {
                    assert!(r[0] >= 0.0 && r[1] >= 0.0 && r[0] + r[2] <= w + 1.0 && r[1] + r[3] <= h + 1.0, "{lang:?} {w}x{h} state {state}: {r:?}");
                }
            }
        }
    }
}
