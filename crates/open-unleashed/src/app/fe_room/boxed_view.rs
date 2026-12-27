//! The view of the boxed cars (`NFS5.3DCAR` widgets: the car compare, the used car's screen): its angle, its size and the
//! cars' own turn.

use glam::Quat;

/// The half-angle of the view the boxed cars are drawn in. The front end's frame makes its
/// second 3D view `[0x65B928]+0x104` current (0x4D3195 → 0x467230) before the widgets' per-frame
/// pass, so a `NFS5.3DCAR` widget's car (0x4C0ACC → 0x4D15E0) goes into that view, not into the
/// room's `+0xFC`. The view is built with 45 (0x4673D5), set to 45 again at the front end's
/// start (0x4D3925…0x4D3936), and no room touches it: 0x4D6240 writes only `+0xFC`'s angle, and
/// `nfs5.dll` patches 37.5 sites, not this one. Drawn with the room's 37.5 the used-car screen's
/// car stood low and to the right and came out wider than its box.
pub(super) const BOX_VIEW_HALF_ANGLE: f32 = 45.0;

/// The clock's milliseconds a boxed car takes for one turn (0x4C086C…).
const TURN_MS: u64 = 20_000;
/// The boxed car's fixed tilt about x, in turns (0x4D1620).
const TILT_TURNS: f32 = 0.02;

/// The size a boxed car's view is rendered at: the 4:3 part of a `w × h` window, as tall as the
/// window (or as wide, on a window narrower than 4:3). 4:3 is the port's choice, not a value read from
/// the exe: the original's screens are 4:3, and the widgets' boxes are laid out for that.
pub(super) fn box_view_size(w: u32, h: u32) -> (u32, u32) {
    if w * 3 >= h * 4 {
        (((h as f32) * 4.0 / 3.0).round() as u32, h)
    } else {
        (w, ((w as f32) * 3.0 / 4.0).round() as u32)
    }
}

/// The turn `FECar3DControl`'s tick gives a boxed car (`positiontype` 1…3, 0x4C086C…0x4C08BD):
/// the clock over twenty seconds' worth of its rate as the yaw (0x4D1600 → 0x532600, about y),
/// the other way round for type 2 (0x4C0896 `fchs`), then a fixed −0.02 turn about x on top
/// (0x4D1620 → 0x5325A0). The car's own rotation, not the room's spin. The sense is the running original's
/// (car compare, 2026-12-15): the left car goes front → nose left → rear, clockwise from above, the right one mirrored.
pub(super) fn boxed_car_rotation(ms: u64, position_type: i64) -> Quat {
    let turns = (ms % TURN_MS) as f32 / TURN_MS as f32;
    let yaw = if position_type == 2 { -turns } else { turns };
    Quat::from_rotation_x(-TILT_TURNS * std::f32::consts::TAU) * Quat::from_rotation_y(yaw * std::f32::consts::TAU)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn the_box_view_is_the_4_3_part_of_the_window() {
        assert_eq!(box_view_size(7680, 2160), (2880, 2160));
        assert_eq!(box_view_size(1920, 1080), (1440, 1080));
        assert_eq!(box_view_size(1024, 768), (1024, 768));
        assert_eq!(box_view_size(1280, 1024), (1280, 960));
    }

    /// Where a point of the boxed view lands on the 640 × 480 design screen.
    fn design_xy(p: [f32; 3]) -> (f32, f32) {
        let ty = (nfs_game::camera::fov_y_window_at(BOX_VIEW_HALF_ANGLE, 4.0 / 3.0) * 0.5).tan();
        let tx = ty * 4.0 / 3.0;
        (320.0 + 320.0 * p[0] / p[2] / tx, 240.0 - 240.0 * p[1] / p[2] / ty)
    }

    #[test]
    fn the_used_car_sits_in_its_box() {
        // `usedcardamage.lay`'s `ID_Used3DCar` (positiontype 3) in its panel: x 327…595, y 188…357
        let (x, y) = design_xy([2.4, -1.2, 6.2]);
        assert!((327.0..595.0).contains(&x) && (188.0..357.0).contains(&y), "{x} {y}");
        // a 4.4 m car side on still fits across the box
        let (l, _) = design_xy([2.4 - 2.2, -1.2, 6.2]);
        let (r, _) = design_xy([2.4 + 2.2, -1.2, 6.2]);
        assert!(l > 327.0 && r < 595.0, "{l} {r}");
    }

    #[test]
    fn one_turn_every_twenty_seconds_with_the_tilt() {
        let tilt = Quat::from_rotation_x(-TILT_TURNS * std::f32::consts::TAU);
        assert!(boxed_car_rotation(0, 3).abs_diff_eq(tilt, 1e-6));
        assert!(boxed_car_rotation(TURN_MS, 3).abs_diff_eq(tilt, 1e-6));
        // a quarter turn in five seconds, type 2 the mirror of types 1 and 3
        let a = boxed_car_rotation(5_000, 3) * Vec3::Z;
        let b = boxed_car_rotation(5_000, 2) * Vec3::Z;
        assert!((a.x + b.x).abs() < 1e-5 && a.x.abs() > 0.9, "{a} {b}");
        // the left car of the compare screen: nose to the viewer (−z), then to the left (−x)
        let nose = |ms| boxed_car_rotation(ms, 1) * Vec3::Z;
        assert!(nose(10_000).z < -0.9 && nose(15_000).x < -0.9, "{} {}", nose(10_000), nose(15_000));
    }
}
