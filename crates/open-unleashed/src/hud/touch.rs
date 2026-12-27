//! PLATFORM GLUE (GitHub #39): the HUD beside the touch screen's pad, whose pedals cover the bottom right corner: the gauges raised to
//! the right edge, the map beside the damage. **Not the original's**; without the pad every element stands where its layout has it.

use crate::hud_cfg::tray::*;
use super::*;

/// PLATFORM GLUE (GitHub #39): what the damage tray takes of the top left corner in either of its forms (the picture 127 x 105, the text
/// 124 x 100).
pub(crate) const TOUCH_DAMAGE: (f32, f32) = (128.0, 105.0);
/// The map's height beside it.
pub(crate) const TOUCH_MAP_H: f32 = MAP_PX as f32;
/// The dials' side in every layout.
const DIAL: f32 = 128.0;
/// The raised gauges' scale.
const DIAL_SCALE: f32 = 0.8;
/// The tachometer's top above the screen's bottom in Config 1 (480 - 307).
const TACH_FROM_BOTTOM: f32 = 173.0;
/// The raised tachometer's top, and how low a long opponent list pushes it.
const DIALS_TOP: f32 = 100.0;
const DIALS_TOP_MAX: f32 = 150.0;
/// A position list that starts above this line stands over the gauges.
const LIST_AT_TOP: i32 = 50;
/// Half of the mirror, and a gap.
const MIRROR_HALF: f32 = 122.0;
/// The map under the damage (a narrow screen): its top, and how much of the camera's cut-out it steps out of (its corner is empty).
const MAP_UNDER_DAMAGE: f32 = 110.0;
const MAP_CUTOUT_SHARE: f32 = 0.75;

/// PLATFORM GLUE (GitHub #39): the touch screen's «gauges raised» layout: the `Display.ScreenLayout` it is up for, the gauges'
/// scale, and what the camera's cut-out takes at the left and right edges (HUD pixels).
#[derive(Clone, Copy)]
pub(super) struct TouchTop {
    pub(super) layout: usize,
    pub(super) scale: f32,
    pub(super) left: f32,
    pub(super) right: f32,
    /// the tachometer's top ([`Hud::touch_dials_top`])
    pub(super) top: f32,
}

thread_local! {
    /// PLATFORM GLUE (GitHub #39): the touch screen's «gauges raised» layout is up for this `Display.ScreenLayout`
    /// ([`Hud::set_touch_top`]): the gauges, the gear and the map are drawn where `Hud::touch_raised` puts them.
    static HUD_TOUCH_TOP: std::cell::Cell<Option<TouchTop>> = const { std::cell::Cell::new(None) };
}

impl Hud {
    /// PLATFORM GLUE (GitHub #39): turn the touch screen's «gauges raised» layout on for `layout` (with the gauges' scale)
    /// or off.
    fn set_touch_top(on: Option<TouchTop>) {
        HUD_TOUCH_TOP.with(|c| c.set(on));
    }

    /// The «gauges raised» layout's lift in pixels: the tachometer's top under the trays of the top right corner
    /// ([`Hud::touch_dials_top`]).
    fn touch_lift() -> f32 {
        let (_, sh) = HUD_PX.with(|c| c.get());
        let top = HUD_TOUCH_TOP.with(|c| c.get()).map_or(DIALS_TOP, |t| t.top);
        (sh as f32 - TACH_FROM_BOTTOM - top).max(0.0)
    }

    /// The raised tachometer's top: 100 HUD pixels, lower under a long opponent list (the last draw's; eight cars take 139).
    fn touch_dials_top(layout: usize) -> f32 {
        let (x, y, w, ..) = Self::element_rects(layout)[POSITION];
        let list = drag::drawn_trays().into_iter().find(|d| d.key == (x, y, w) && d.rect.1 < LIST_AT_TOP);
        list.map_or(DIALS_TOP, |d| (d.rect.1 + d.rect.3 + 3) as f32).clamp(DIALS_TOP, DIALS_TOP_MAX)
    }

    /// The gauges' group point (render-target pixels): the raised tachometer's top right corner, which the scale keeps in place.
    pub(super) fn touch_dials() -> Option<(f32, (f32, f32))> {
        let t = HUD_TOUCH_TOP.with(|c| c.get())?;
        let (px, py) = Self::touch_base(Self::element_rects(0)[TACH]);
        Some((t.scale, (px + DIAL, py - Self::touch_lift())))
    }

    /// Where a gauge stands before the lift (render-target pixels): Config 1's derived place whatever the layout (Config 4 has the
    /// dials on the left, where the pad's buttons are), never the profile's stored one or a
    /// drag's, which may hold a place already lifted (the gauges then left the screen).
    fn touch_base((x, y, w, h, passes): (f32, f32, f32, f32, u8)) -> (f32, f32) {
        let (sw, sh) = HUD_PX.with(|c| c.get());
        let (fx, fy) = Self::derived_frac(x, y, w, h, passes);
        ((fx as f64 * sw as f64).trunc() as f32, (fy as f64 * sh as f64).trunc() as f32)
    }

    /// Whether a HUD `w` pixels wide holds the map between the damage and the mirror.
    pub(crate) fn touch_map_top(w: f32) -> bool {
        TOUCH_DAMAGE.0 + MAP_PX as f32 <= w / 2.0 - MIRROR_HALF
    }

    /// Whether the «gauges raised» layout is up.
    pub(crate) fn touch_top() -> bool {
        HUD_TOUCH_TOP.with(|c| c.get()).is_some()
    }

    /// PLATFORM GLUE (GitHub #39): where the «gauges raised» layout puts the element whose design rectangle is `(x, y, w)`
    /// (render-target pixels): the gauges and the digital readouts lifted together and scaled
    /// toward the tachometer's top right corner, the map beside the damage (under it on a narrow screen). Every other element stays where its layout has it.
    pub(super) fn touch_raised(x: f32, y: f32, w: f32) -> Option<(f32, f32)> {
        let TouchTop { layout, scale, left, right, .. } = HUD_TOUCH_TOP.with(|c| c.get())?;
        let rects = Self::element_rects(layout);
        let k = rects.iter().position(|e| e.0 == x && e.1 == y && e.2 == w)?;
        let beside = Self::touch_map_top(Self::screen().0);
        match k {
            // beside the damage, and the leader's picture (whose place that is) beside the map
            TRACK_MAP if beside => Some((TOUCH_DAMAGE.0, 0.0)),
            LEADER if beside => Some((TOUCH_DAMAGE.0 + MAP_PX as f32 + 1.0, 0.0)),
            // under the damage: close to the camera, its empty edge a little under it
            TRACK_MAP => Some(((left * MAP_CUTOUT_SHARE).round(), MAP_UNDER_DAMAGE)),
            // the gear stands over the speedometer, beside the tachometer: clear of both and of the camera
            GEAR => {
                let (_, (rx, ty)) = Self::touch_dials()?;
                Some(((rx - DIAL * scale - 3.0 - w).round(), ty))
            }
            SPEED | TACH_DIGITAL | TACH | SPEEDOMETER => {
                let (_, (rx, ty)) = Self::touch_dials()?;
                let base = Self::touch_base(Self::element_rects(0)[k]);
                let lifted = (base.0, base.1 - Self::touch_lift());
                // the tray's top right corner follows the scale, the tray keeps its size
                let (cx, cy) = (rx + (lifted.0 + w - rx) * scale, ty + (lifted.1 - ty) * scale);
                // the dials themselves are scaled as drawn (`Hud::sprites`): here only lifted, and always at the screen's edge; the trays
                // with their digits step out of the camera's cut-out
                Some(if matches!(k, TACH | SPEEDOMETER) { lifted } else { (cx - w - right, cy) })
            }
            _ => None,
        }
    }
}

impl App {
    /// The layout beside the pad for a HUD `w` pixels wide, or none (no touch screen, a real pad in use).
    pub(super) fn touch_top_sync(&self, layout: usize, w: u32) {
        let up = crate::app::touch::enabled() && !self.gamepads.real_pad();
        Hud::set_touch_top(up.then(|| {
            let (left, right) = self.touch_cutout(w);
            TouchTop { layout, scale: DIAL_SCALE, left, right, top: Hud::touch_dials_top(layout) }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GitHub #39: a profile whose stored places are already lifted (or dragged anywhere) leaves the raised gauges on the screen, and
    /// lifting is not repeated.
    #[test]
    fn the_raised_gauges_ignore_the_stored_places() {
        const GAUGES: [usize; 4] = [GEAR, SPEED, TACH, SPEEDOMETER];
        HUD_PX.with(|c| c.set((1041, 480)));
        let place = |k: usize| {
            let (x, y, w, h, p) = Hud::element_rects(0)[k];
            let (ox, oy) = Hud::origin();
            let (ax, ay) = Hud::anchor_passes(x, y, w, h, p);
            (ax + ox, ay + oy)
        };
        Hud::set_stored(0, None);
        let top = |left, right| Hud::set_touch_top(Some(TouchTop { layout: 0, scale: DIAL_SCALE, left, right, top: DIALS_TOP }));
        top(0.0, 0.0);
        let want: Vec<_> = GAUGES.map(place).to_vec();
        for (x, y) in &want {
            assert!(*x > 520.0 && *x < 1041.0 && *y >= 90.0 && *y < 330.0, "{x} {y}");
        }
        Hud::set_stored(0, Some([(0.8, -0.225); 13]));
        assert_eq!(GAUGES.map(place).to_vec(), want);
        // the camera's cut-out leaves the gear and the dials where they are
        top(72.0, 0.0);
        assert_eq!(place(TRACK_MAP), (128.0, 0.0));
        assert_eq!(place(LEADER), (249.0, 0.0));
        assert_eq!(place(TACH), want[2]);
        // a narrow screen keeps the map under the damage
        HUD_PX.with(|c| c.set((640, 480)));
        assert_eq!(place(TRACK_MAP), (54.0, 110.0));
        HUD_PX.with(|c| c.set((1041, 480)));
        top(0.0, 72.0);
        assert_eq!(place(TACH), want[2]);
        assert_eq!(place(GEAR), want[0]);
        // the gear's tray ends over the speedometer's scaled top and left of the tachometer
        let speedo_top = want[2].1 + (want[3].1 - want[2].1) * DIAL_SCALE;
        assert!(want[0].1 + 35.0 <= speedo_top && want[0].0 + 85.0 <= 1041.0 - DIAL * DIAL_SCALE);
        // Config 4's dials, on the left without the pad, stand on the right as well
        let dial = Hud::element_rects(3)[TACH];
        Hud::set_touch_top(Some(TouchTop { layout: 3, scale: DIAL_SCALE, left: 0.0, right: 0.0, top: DIALS_TOP }));
        let at = Hud::anchor_passes(dial.0, dial.1, dial.2, dial.3, 1);
        let (ox, oy) = Hud::origin();
        assert_eq!((at.0 + ox, at.1 + oy), want[2]);
        Hud::set_touch_top(None);
        assert!(place(TACH).1 < 0.0);
        Hud::set_stored(0, None);
    }
}
