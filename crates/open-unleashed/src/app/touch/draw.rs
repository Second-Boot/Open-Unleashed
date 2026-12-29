//! The pad on the screen.

use super::*;
use super::spots::Spot;
use crate::app::race_panel::Pen;

/// The small mark that says where the stick is when no thumb is on it: hundredths of the height from the safe area's left and the
/// screen's bottom, and its radius.
const STICK_HOME: (f32, f32, f32) = (16.0, 22.0, 5.0);
/// The tilt's mark at the bottom centre, in hundredths of the height: its travel, its height over the edge, its radius and the centre's.
const TILT_TRAVEL: f32 = 30.0;
const TILT_Y: f32 = 4.0;
const TILT_MARK: f32 = 1.6;
const TILT_CENTRE: f32 = 0.8;
/// The thinnest line, in pixels, and a control's ring and the stick's as shares of their radii.
const LINE_MIN: f32 = 1.5;
const RING: f32 = 0.05;
const STICK_RING: f32 = 0.03;
/// The stick's knob, a share of its reach.
const KNOB: f32 = 0.3;

const fn white(a: f32) -> [f32; 4] {
    [1.0, 1.0, 1.0, a]
}

impl Control {
    fn tint(self) -> [f32; 3] {
        match self {
            Control::Gas => [0.35, 1.0, 0.45],
            Control::Brake => [1.0, 0.35, 0.3],
            _ => [1.0, 1.0, 1.0],
        }
    }

    /// Which way the arrow on a panel's button points.
    fn arrow(self) -> Option<(f32, f32)> {
        match self {
            Control::PanelUp => Some((0.0, -1.0)),
            Control::PanelDown => Some((0.0, 1.0)),
            Control::LvlDown => Some((-1.0, 0.0)),
            Control::LvlUp => Some((1.0, 0.0)),
            _ => None,
        }
    }
}

impl App {
    /// The pad, over everything of the race's.
    pub(crate) fn touch_overlay(&mut self) {
        let photo = self.touch_photo();
        if !photo && !self.touch_driving() {
            return;
        }
        self.panel_font_ready();
        let (w, h, left, _) = self.touch_geometry();
        let (Some(font), Some(white)) = (self.panel.font.as_ref(), self.panel.white) else { return };
        let pen = Pen { font, white, w, h };
        let mut out = Vec::new();
        for s in &self.touch_spots() {
            self.touch_draw_spot(&pen, &mut out, s);
        }
        self.touch_draw_steering(&pen, &mut out, left, photo);
        self.scene.sprites.extend(out);
    }

    fn touch_draw_spot(&self, pen: &Pen, out: &mut Vec<Sprite>, s: &Spot) {
        let [r, g, b] = s.c.tint();
        let on = self.touch.fingers.values().any(|f| matches!(f, Finger::Button(c) if *c == s.c));
        // an outline at rest, so the road shows through
        if on {
            disc(pen, out, s.x, s.y, s.r, [r, g, b, 0.4]);
        }
        ring(pen, out, s.x, s.y, s.r, (s.r * RING).max(LINE_MIN), [r, g, b, if on { 0.8 } else { 0.4 }]);
        let ink = white(if on { 0.9 } else { 0.55 });
        // an arrow says which way a panel button goes, the label makes room for it
        let (mut tx, mut ty) = (s.x, s.y);
        if let Some(d) = s.c.arrow() {
            (tx, ty) = (s.x - d.0 * s.r * 0.22, s.y - d.1 * s.r * 0.2);
            let (ax, ay, a) = (s.x + d.0 * s.r * 0.42, s.y + d.1 * s.r * 0.36, s.r * 0.3);
            tri(pen, out, [ax + d.0 * a, ay + d.1 * a], [ax - d.1 * a, ay + d.0 * a], [ax + d.1 * a, ay - d.0 * a], ink);
        }
        if matches!(s.c, Control::LvlDown | Control::LvlUp) {
            sign(pen, out, tx, ty, s.r, s.c == Control::LvlUp, ink);
            return;
        }
        let [en, ru] = s.c.label(self.panel.open);
        let t = self.panel_str(en, ru);
        let size = (s.r * if s.c == Control::Steer { 0.55 } else { 0.42 }).clamp(9.0, pen.h * 0.04);
        // a long label shrinks to stay clear of the ring
        let size = size * (s.r * 1.6 / pen.width(&t, size).max(1.0)).min(1.0);
        let tw = pen.width(&t, size);
        pen.text(out, &t, (tx - tw / 2.0).round(), (ty - size / 2.0).round(), size, ink);
    }

    /// What steers: the sticks under the thumbs, else a mark of where the race's is; the tilt's own mark.
    fn touch_draw_steering(&self, pen: &Pen, out: &mut Vec<Sprite>, left: f32, photo: bool) {
        let (w, h) = (pen.w, pen.h);
        let u = duo::unit(h);
        let reach = STICK_REACH * u;
        let line = (reach * STICK_RING).max(LINE_MIN);
        let mut any = false;
        for f in self.touch.fingers.values() {
            if let Finger::Stick { x0, y0, x, y } | Finger::Look { x0, y0, x, y } = *f {
                any = true;
                // the race panel's text stays clear: the race steers with x alone, so the stick may be drawn lower
                let y0 = if self.panel.open && !photo { y0.max(PANEL_BOTTOM * h + reach + u) } else { y0 };
                let ky = if photo { y.clamp(y0 - reach, y0 + reach) } else { y0 };
                ring(pen, out, x0, y0, reach, line, white(0.3));
                disc(pen, out, x.clamp(x0 - reach, x0 + reach), ky, reach * KNOB, white(0.35));
            }
        }
        if photo {
            return;
        }
        match self.touch_steer() {
            TouchSteer::Floating if !any && duo::here() => {
                let (cx, cy) = self.touch_duo_stick();
                ring(pen, out, cx, cy, STICK_HOME.2 * u, LINE_MIN, white(0.25));
            }
            TouchSteer::Floating if !any => ring(pen, out, left + STICK_HOME.0 * u, h - STICK_HOME.1 * u, STICK_HOME.2 * u, LINE_MIN, white(0.25)),
            TouchSteer::Fixed if !any => {
                let (cx, cy) = self.touch_stick_home();
                ring(pen, out, cx, cy, reach, line, white(0.25));
                disc(pen, out, cx, cy, reach * KNOB, white(0.2));
            }
            TouchSteer::Tilt => {
                let y = h - TILT_Y * u;
                disc(pen, out, w / 2.0 + self.touch.tilt.value * TILT_TRAVEL * u / 2.0, y, TILT_MARK * u, white(0.5));
                ring(pen, out, w / 2.0, y, TILT_CENTRE * u, LINE_MIN, white(0.3));
            }
            _ => {}
        }
    }
}

/// The minus or the plus of a level button, drawn: the English data's font has no plus, and its minus is a dot at this size.
fn sign(pen: &Pen, out: &mut Vec<Sprite>, x: f32, y: f32, r: f32, plus: bool, ink: [f32; 4]) {
    let (l, t) = (r * 0.5, r * 0.08);
    pen.quad(out, x - l / 2.0, y - t / 2.0, l, t, ink);
    if plus {
        let arm = (l - t) / 2.0;
        pen.quad(out, x - t / 2.0, y - l / 2.0, t, arm, ink);
        pen.quad(out, x - t / 2.0, y + t / 2.0, t, arm, ink);
    }
}

const SIDES: usize = 40;

fn tri(pen: &Pen, out: &mut Vec<Sprite>, a: [f32; 2], b: [f32; 2], c: [f32; 2], color: [f32; 4]) {
    let at = |p: [f32; 2]| [p[0] / pen.w, p[1] / pen.h];
    out.push(Sprite {
        texture: pen.white,
        pos: [0.0, 0.0],
        size: [0.0, 0.0],
        uv_min: [0.0, 0.0],
        uv_max: [1.0, 1.0],
        color,
        rotation: 0.0,
        pivot: [0.0, 0.0],
        tri: Some(([at(a), at(b), at(c)], [color; 3])),
        corner_colors: None,
        depth: None,
    });
}

fn on_circle(x: f32, y: f32, r: f32, i: usize) -> [f32; 2] {
    let t = i as f32 / SIDES as f32 * std::f32::consts::TAU;
    [x + r * t.cos(), y + r * t.sin()]
}

fn disc(pen: &Pen, out: &mut Vec<Sprite>, x: f32, y: f32, r: f32, color: [f32; 4]) {
    for i in 0..SIDES {
        tri(pen, out, [x, y], on_circle(x, y, r, i), on_circle(x, y, r, i + 1), color);
    }
}

fn ring(pen: &Pen, out: &mut Vec<Sprite>, x: f32, y: f32, r: f32, width: f32, color: [f32; 4]) {
    for i in 0..SIDES {
        let (a, b) = (on_circle(x, y, r, i), on_circle(x, y, r, i + 1));
        let (c, d) = (on_circle(x, y, r - width, i), on_circle(x, y, r - width, i + 1));
        tri(pen, out, a, b, c, color);
        tri(pen, out, b, d, c, color);
    }
}
