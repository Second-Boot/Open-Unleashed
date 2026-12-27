//! Cameras: the chase / cockpit views, the animated cameras and the head look.

use crate::*;

mod build;
mod pass;
mod views;

impl App {
    /// The shadow projector a car at `pos` takes, 0x43A6F1 → 0x456160 (`crp-geometry.md` §8),
    /// only while `[0x6197CA]` is set — `Graphics.CarChrome` = High (0x44EF19…0x44EF33; Low and
    /// Medium clear it, `lighting.md` §5.3). The candidates are the projectors in the map
    /// `[0x627DFC]`, which register as their articles draw (0x450DBD → 0x456090,
    /// `TrackWorld::register_projectors` from this frame's walk), and that map is made with the
    /// track (0x455F60 ← 0x46907E, beside `RdrKeys`) and deleted with it (0x455FF0 ← 0x46912C),
    /// never cleared between frames — so a projector stays a candidate from its article's first
    /// draw on. The port registers before the frame's cars draw; the original's queue runs the hook
    /// with the track's other queued parts, at most a frame apart (the queue's flush order is not read).
    pub(crate) fn projector_planes(&self, pos: Vec3) -> Option<([f32; 4], [f32; 4])> {
        if self.choice_index(choice::GRAPHICS_CAR_CHROME).is_none_or(|(i, _)| i < 2) {
            return None;
        }
        self.world.as_ref().and_then(|w| w.projector_for(pos)).map(|q| (q.u, q.v))
    }

    /// The `.tpg` entry test's `testdrive` context (0x439E75…0x439EC1): on `skidpad` an entry's
    /// `testdrive` must equal `[0x6573E8] == 9` — `Game.GameType` 9 is a Factory Driver mission —
    /// and elsewhere `testdrive = 1` rules it out. `Some(mission)` on `skidpad`, `None` elsewhere.
    pub(crate) fn skidpad_rule(&self) -> Option<bool> {
        // `[0x6573E8]` is the block's `FEGAME_TYPE`: a playback's is the recording's (`Replay_begin` 0x413CF0),
        // a live race's the launch's — the port's mission standing for type 9
        let factory_mission = match self.replay.setup.fegame_type.filter(|_| self.playback_running()) {
            Some(t) => t == 9,
            None => self.mission.is_some(),
        };
        self.track.name.eq_ignore_ascii_case("skidpad").then_some(factory_mission)
    }

    /// The view the camera is on, by the original's ids (`nfs_game::camera`).
    /// `Graphics.WideScreen` on (`[0x657D5C]`, `camera::WIDESCREEN_BAND`).
    pub(crate) fn widescreen(&self) -> bool {
        self.choice_index(choice::GRAPHICS_WIDE_SCREEN).is_some_and(|(i, _)| i == 1)
    }

    pub(crate) fn camera_view(&self) -> u16 {
        // diagnostic: `NFS_VIEW=<id>` (decimal: 10 CircleCam, 11 SplineCam, 20 DirectorsCam …) holds
        // the slot on that view, for screenshots of views outside the car's cycle
        if let Some(v) = nfs_game::config::cfg().nfs_view.as_str().and_then(|v| v.parse::<u16>().ok()) {
            return v;
        }
        if let Some(v) = self.replay_view() {
            return v;
        }
        if self.cam.anim_cam != AnimCamSlot::Off {
            return 0x0E;
        }
        self.camera_cycle
            .get(self.camera_mode as usize)
            .copied()
            .unwrap_or(0x02)
    }

    /// The view a **playing** replay is on — its own nine-entry cycle (`replay::CAMERA_IDS`, the
    /// table 0x5CC654), not the car's camera list. 0x414953 applies the entry: `0x14` is the
    /// track-side "TV" camera only while the track has camera nodes and **id 3** (`TailCam1`) when
    /// it has none, and every other id goes through as it is.
    ///
    /// `0x0A CircleCam` circles the car (0x462980) and `0x0B SplineCam` follows the slices
    /// (0x463410); both are ported.
    pub(crate) fn replay_view(&self) -> Option<u16> {
        let playing = self.replay.stream.as_ref().is_some_and(|r| {
            matches!(r.mode, nfs_game::replay::Mode::Playing | nfs_game::replay::Mode::Exhausted)
        });
        if !playing {
            return None;
        }
        let id = *nfs_game::replay::CAMERA_IDS.get(self.replay.camera as usize)?;
        Some(nfs_game::replay::apply_camera(id as u8, self.track_has_camera_nodes()) as u16)
    }

    /// `LINEAR_TRACK [0x657494]` = `trk+0x6E != 1` (`modes.md` §2): the track is point-to-point.
    pub(crate) fn linear_track(&self) -> bool {
        // A race the original launches with `fe.txt`'s `fe = 0` runs no 0x4ECDF0 and has `LINEAR_TRACK` from the
        // file's `linear_track` key (0 for a missing one: the option block is cleared, `modes.md` §1.2, `hud.md`
        // §3.7). The port's command-line race with the shipped `fe = 1` file stays the front end's rule.
        if self.fe0 && self.registry.get("fe").is_some_and(|v| v.trim().parse::<u32>() == Ok(0)) {
            return self.registry.u32("linear_track", 0) != 0;
        }
        self.track_is_linear()
    }

    /// The track's own record says point-to-point (`!circuit`; a track with no record is a circuit).
    pub(crate) fn track_is_linear(&self) -> bool {
        !self.records.track(&self.track.name).map(|t| t.circuit).unwrap_or(true)
    }

    /// `0x46D960()` — whether the track carries any camera node at all, which is what decides
    /// between the "TV" camera and its fallback both at 0x413F3A and at 0x414960.
    fn track_has_camera_nodes(&self) -> bool {
        self.track_cameras.as_ref().is_some_and(|t| !t.cameras.is_empty())
    }

    /// `SKYRENDERING` `[0x657D9C]` (the `Graphics.SkyRendering` choice, or `NFS_SKY_LEVEL`): where
    /// 0x459950 starts its search for the colour record and 0x45FB80's block level.
    pub(crate) fn sky_level(&self) -> usize {
        nfs_game::sky::forced_level().unwrap_or_else(|| self.choice_index(choice::GRAPHICS_SKY_RENDERING).map_or(0, |(i, _)| i))
    }

    /// A car's `R3DSkyMapTextureLayer` (`RE/notes/lighting.md` §3.2): the maps of its own slice's
    /// section, only while `[0x6197CB]` is set — `Graphics.CarChrome` = High (0x43A730; below it
    /// 0x43A780 binds none and the pass draws nothing). `origin` is the car's `car+0x330`.
    pub(crate) fn sky_map_for(&self, origin: Vec3, slice: usize) -> Option<nfs_renderer::SkyMap> {
        if self.choice_index(choice::GRAPHICS_CAR_CHROME).is_none_or(|(i, _)| i < 2) {
            return None;
        }
        let record = self.slices.as_ref()?.slices.get(slice)?;
        self.world.as_ref()?.sky_map(origin, slice, record)
    }

    /// **The camera slots set up again — 0x4640B0**, which the session loop runs on every pass
    /// (0x4B6DB9: a new race, a restart, the automatic replay). For each slot it takes the viewed
    /// car's position and matrix afresh, puts the view `+0xA8` to 0x0E (`AnimCam`, the start
    /// animation) and the cycle index `+0xAA` to 0 (0x4641BC / 0x4641C5), the flag bytes `+0xAC…
    /// +0xAF`, `+0xB0…+0xB4` to 0, `+0xC0` to 0xFF and `+0xC4` to 0x40, and the offset `+0x08` to
    /// −4 × the car's `+0x37C` row (0x465CF0). When the start animation is over, 0x462F30 gives a
    /// live race's slot its car's first camera, `car[n].camera[0]` (`[0x658294 + n·0x580]`,
    /// 0x46321B…0x46322C) — **every race opens on the list's first view**, whichever the player
    /// had cycled to (`I_CYCLECAMERA` 0x465A60 steps `+0xAA`) — and that SetSlotView 0x465790
    /// starts the followers again: the settle count `+0xC1` = 0x32 (0x465848), the yaw `+0xC6`
    /// and its step `+0xC8` 0 (0x4658B2 / 0x4658B9), the offset (0x465805). The port keeps the
    /// slot's followers on `App`, so they go back to what they were before the first race.
    /// *(Until 2026-09-26 the view the last race ended on carried into the next, the follower
    /// state with it; and the front end's `Camera.Current` click set the race's first view —
    /// the launch 0x4EF010 never reads that accessor.)* The slot starts on `AnimCam`
    /// (`AnimCamSlot::Start`, `camera_anim_step`). `NFS_CAMERA` (diagnostic) still names another
    /// index, and then skips the opening animation.
    /// **Slot 0's `AnimCam` update, 0x462F30** (dispatch 0x463FFE), for the frame's latest game
    /// tick. With no player in `+0x0C` it asks 0x471A50 for the next (`anim_cam::pick`); the start
    /// is `gGameTick` then — **0** for the pick of 0x4640B0's own dispatch, 0x414EB0 having
    /// zeroed the clock just before. Each update samples the player at `gGameTick − start`
    /// (`anim_cam::sample`) and builds the slot from it (`anim_cam::pose`). When there is none, or
    /// it has run out (status 2, 0x462F89), the slot leaves the view (0x463084): in a live race
    /// SetSlotView gives it `car[n].camera[0]` (0x46321B…0x46322C; `+0xAC` bit 0 is clear, 0x4640B0
    /// wrote `0x20`), the player is deleted and the dispatcher runs again (0x46324A) — the new
    /// view's update runs in the same tick. So every live race opens on 119 keys at 1/28 s, 272
    /// game ticks (4.25 s of the 7 s countdown), then the list's first camera.
    ///
    /// In a replay the pass's dispatch still picks (the counter steps) and samples once, but
    /// `Replay_startRace` 0x413EA0, run right after 0x4640B0, puts the slot on the track's
    /// opening camera through 0x413960 → SetSlotView (or 0x4659E0 with view 0x0A without camera
    /// nodes), so a replay never shows the animation (`replay_view` rules there).
    ///
    /// Diagnostic: `NFS_VIEW=14` holds the view, and the update then picks the next path each time
    /// one runs out (0x462F58 with `+0x0C` cleared at 0x463244), as the original's slot would if
    /// nothing moved it off 0x0E.
    pub(crate) fn camera_anim_step(&mut self, tick: u64, car_pos: Vec3, car_rot: Quat) -> Option<(Vec3, glam::Mat3)> {
        let held = nfs_game::config::cfg().nfs_view.as_str().and_then(|v| v.parse::<u16>().ok()) == Some(nfs_game::camera::view::ANIM);
        if held && self.cam.anim_cam == AnimCamSlot::Off {
            self.cam.anim_cam = AnimCamSlot::Start;
        }
        if self.cam.anim_cam == AnimCamSlot::Start {
            self.anim_cam_pick(0);
        }
        if !held && self.replay_view().is_some() {
            self.cam.anim_cam = AnimCamSlot::Off;
        }
        let AnimCamSlot::Playing { index, start } = self.cam.anim_cam else { return None };
        // `tick` is the count of ticks done: the update of the count's last tick runs at `gGameTick = tick − 1`
        // (0x414FF0 counts at its end; its Sc64 dispatch reads the pre-increment value). PA-SCENES: the original's
        // slot 0 per tick (gdb, eye `0x627EA4`) leaves the animation on the update at gGameTick 273 (the first
        // count shown with the cockpit eye is 274); the port's was one tick ahead, over at count 273
        let ticks = tick as i64 - 1 - start as i64;
        match self.cam_anims.get(index).and_then(|t| nfs_game::camera::anim_cam::sample(t, ticks)) {
            Some((a, t)) => {
                let car = glam::Mat3::from_quat(car_rot).transpose();
                let (eye, m) = nfs_game::camera::anim_cam::pose(a, t, car, car_pos);
                tracing::debug!(ticks, index, local = ?t, fwd = ?(car * m.row(2)), "AnimCam sample");
                Some((eye, m))
            }
            None => {
                tracing::info!(tick, index, "AnimCam over (0x463084): the slot takes the cycle's first view");
                if held {
                    self.anim_cam_pick(tick);
                    return self.camera_anim_step(tick, car_pos, car_rot);
                }
                self.cam.anim_cam = AnimCamSlot::Off;
                None
            }
        }
    }

    /// 0x462F58…0x462F64: the next `CmAn` player into the slot, started at game tick `start`.
    fn anim_cam_pick(&mut self, start: u64) {
        self.cam.anim_cam = match nfs_game::camera::anim_cam::pick(&mut self.cam.anim_cam_counter, self.cam_anims.len()) {
            Some(index) => AnimCamSlot::Playing { index, start },
            None => AnimCamSlot::Off,
        };
        tracing::debug!(state = ?self.cam.anim_cam, "AnimCam pick (0x471A50)");
    }

    pub(crate) fn camera_slot_reset(&mut self) {
        let forced = nfs_game::config::cfg().nfs_camera.as_str().and_then(|v| v.parse::<u8>().ok());
        self.camera_mode = forced.unwrap_or(0);
        self.cam.anim_cam = if forced.is_some() { AnimCamSlot::Off } else { AnimCamSlot::Start };
        self.cam.chase_offset = None;
        self.cam.cam_follow = None;
        self.cam.slot_view = None;
        self.cam.chase_settle = 0;
        self.cam.look_yaw = None;
        self.cam.orbit = Orbit::default();
        self.cam.camera_tick = 0;
        self.audio_cam = None;
        self.cam.cam_hist.clear();
        self.cam.flip_side = None;
        self.cam.slope_wrong = None;
        self.cam.slot_eye = None;
        // the pass's SetSlotView zeroes the wander too (0x4657A0…0x4657F3)
        self.cam.replay_wander = Default::default();
        self.cam.circle = (nfs_game::camera::CircleCam::default(), 0xFFFF, 0);
        self.cam_slice = None;
    }
}

/// The state of the camera slot (the original's slot 0 and what `SetSlotView` 0x465790, `AnimCam` 0x462F30 and the views' updates keep
/// in it, apart from the camera matrix [`App::camera`] and the trackside cameras' TV slot): the part [`CamSlotState`] swaps for the audio
/// listener's second copy of the slot.
#[derive(Debug, Clone)]
pub(crate) struct CameraSlot {
    /// Camera slot 0 on **`AnimCam`** (view 0x0E), the race's opening animation
    /// (`nfs_game::camera::anim_cam`): 0x4640B0 puts every pass's slot on it, 0x462F30 plays one
    /// of the track's `CmAn` paths and gives the slot `car[n].camera[0]` when it is over.
    pub(crate) anim_cam: AnimCamSlot,
    /// `[0x62893C]`, the `CmAn` rotation counter 0x471A50 steps before each pick — a `.bss` word
    /// nothing resets, so it runs on across races and sessions.
    pub(crate) anim_cam_counter: u32,
    /// The chase camera's slot state (0x461E80): the eye's offset from the car `+0x08`, the view it
    /// was built for, and the `+0xC1` settle count SetSlotView starts at 0x32 (0x465848).
    pub(crate) chase_offset: Option<(Vec3, u16)>,
    pub(crate) chase_settle: u8,
    /// PORT-DEVIATION D8 (camera followers): the follower views' offset from the car as of the previous and the
    /// latest game tick, and the latest tick's pose; the draw interpolates between them ([`CamFollow`]).
    pub(crate) cam_follow: Option<CamFollow>,
    /// The view slot 0 was on at the last camera pass: a change is a SetSlotView, whose seed 0x465CF0 of the
    /// offset `+0x08` (`chase_offset`) the pass applies. `None` until the first pass (the race's init).
    pub(crate) slot_view: Option<u16>,
    pub(crate) slot_seen: (u32, u32),
    /// The bumper / driver slot's look-around yaw `+0xC6` in degrees (0x4611C0,
    /// `camera::look_step`) and the view it belongs to; a view switch starts it again at 0
    /// (SetSlotView 0x4658B2).
    pub(crate) look_yaw: Option<(i16, u16, bool)>,
    /// Look left, right and forward — input bits 0x14 / 0x15 / 0x16 as `RaceFrame` last read them
    /// (`[0x5E99B4]` / `[0x5E99AC]` / `[0x5E99A8]`, 0x415AFA…0x415B2C): held levels, not read
    /// while the pause is on (0x415982), so they keep their value through it.
    pub(crate) look_held: [bool; 3],
    /// The pause orbit (0x4617C0): slot 0's yaw `+0xC6` / step `+0xC8` and its offset.
    pub(crate) orbit: Orbit,
    /// The game tick the camera slot was last updated for. The dispatcher 0x463C30 is a **64 Hz**
    /// scheduler entry (`Sched_insert(Sc64, 0x463C30, 0)` at 0x414F8C, run by every `GameTick`
    /// 0x414FF0), so the slot's followers (the chase / heli offset, the driver's head lag, the
    /// look-around yaw, BlimpCam, CircleCam, SplineCam, 0x462B80's zoom) step once per game tick,
    /// not once per drawn frame: a frame applies `tick − camera_tick` updates.
    pub(crate) camera_tick: u64,
    /// The last game ticks' [`CamTick`]s: a frame that spans several ticks steps the
    /// chase / heli follower once per tick against that tick's own pose, as `Sc64` does. Not capped:
    /// 0x4152E0's catch-up loop (0x415BD4, `[0x606AA0] <= [0x606A9C]`) has no bound on the ticks a
    /// frame runs, so every tick the camera has not stepped yet stays (trimmed after each camera pass).
    pub(crate) cam_hist: std::collections::VecDeque<CamTick>,
    /// The roll-over camera's side, `+0xC3` bit 0 (0x463CC6…0x463CFB), latched on the first
    /// tilted update and dropped once the car is upright again (`+0xC2` = 0, 0x463D03).
    pub(crate) flip_side: Option<bool>,
    /// ENHANCEMENT E48: the wrong-way side the chase / heli slope lift sampled by last (`camera::steady_slope_wrong`);
    /// `None` with E48 off or outside a lifted view. Camera state only.
    pub(crate) slope_wrong: Option<bool>,
    /// The chase / heli slot's eye `+0x24` as its update left it (before the build's clamps, which
    /// work on a copy, 0x4651BF…0x4651DB) — the "old eye" of the next update's ceiling test.
    pub(crate) slot_eye: Option<Vec3>,
    /// The playback's wander of the aim point (`camera::ReplayWander`, 0x464C2B…0x464E42) and the
    /// (chosen camera, view word, trackside switch count) it was started under: SetSlotView
    /// 0x465790 zeroes it, which the port takes as a change of that key, and at a pass's start
    /// (`camera_slot_reset`). Read 2026-09-30: 0x465790 has five callers, all covered —
    /// 0x413960 twice (the trackside switch: the count; and the mode-3 cop view 0x0B → 0x0A, guarded
    /// by `[0x627F3C] == 10`, a word change), 0x4659E0 from 0x413EA0 (a replay's start) and 0x414850
    /// (a race's start: `camera_slot_reset`), and 0x462F30's two (`AnimCam`, view 0x0E, ending in
    /// SetSlotView(0x0A): the view word changes). So every SetSlotView either starts a pass or
    /// changes one of the three — CONFIRMED, no approximation left.
    pub(crate) replay_wander: (nfs_game::camera::ReplayWander, (u16, u16, u32)),
    /// CircleCam's slot words (`camera::CircleCam`), the view they belong to and the trackside
    /// switch count they were started under: SetSlotView resets the count on a view change and on
    /// every enabled switch.
    pub(crate) circle: (nfs_game::camera::CircleCam, u16, u32),
}

impl CameraSlot {
    /// A fresh slot: the race's start state before `camera_slot_reset`.
    pub(crate) fn new() -> Self {
        CameraSlot {
            anim_cam: AnimCamSlot::Off,
            anim_cam_counter: 0,
            chase_offset: None,
            chase_settle: 0,
            cam_follow: None,
            slot_view: None,
            slot_seen: (0, 0),
            look_yaw: None,
            look_held: [false; 3],
            orbit: Orbit::default(),
            camera_tick: 0,
            cam_hist: Default::default(),
            flip_side: None,
            slope_wrong: None,
            slot_eye: None,
            replay_wander: Default::default(),
            circle: (nfs_game::camera::CircleCam::default(), 0xFFFF, 0),
        }
    }
}

/// Everything one pass of the camera slot (`App::camera_pass`) reads from the last and leaves for the
/// next: the state of one slot. The render's slot is the `App`'s own fields; the audio update's copy
/// ([`App::audio_cam`]) is swapped in for its pass ([`App::swap_cam_slot`]).
#[derive(Debug, Clone)]
pub(crate) struct CamSlotState {
    pub(crate) camera: Camera,
    pub(crate) slot: CameraSlot,
    pub(crate) tv: Option<nfs_game::cameras::TvSlot>,
}

/// Slot 0's `AnimCam` state: the view `+0xA8` on 0x0E and the player in `+0x0C`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AnimCamSlot {
    /// on another view
    #[default]
    Off,
    /// 0x4640B0 has put the slot on 0x0E with no player (`+0x0C` = 0, 0x464129): the dispatch at
    /// its end (0x4642D1) picks one at the pass's `gGameTick` 0
    Start,
    /// playing animation `index`, started at game tick `start`
    Playing { index: usize, start: u64 },
}

/// The pause orbit's state, slot 0's words `+0xC6` (the yaw, 1/1024 turns — the same word the
/// look-around uses in degrees for views 0 and 1) and `+0xC8` (its step a frame, `[0x627F48]`),
/// both zeroed as the pause opens (0x461740); `base` is the offset the orbit turns. The camera
/// is built once a frame, and so the yaw steps once a frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Orbit {
    pub(crate) yaw: i16,
    pub(crate) step: i16,
    pub(crate) base: Option<Vec3>,
}

/// A car's headlight ramp, 0x43950E…0x4396A1: `{start, duration, from, to}` at `[car+0x64]+0x110`
/// and the flag `+0x567` it compares the lamp bit with, all in units of the full level `+0x70`.
/// On a change of the bit the flag takes it at once; a ramp still running (`now − start <
/// duration`, `jb`) then keeps going and the change starts nothing. Otherwise the value the old
/// ramp had reached becomes `from` (its `to` when it had run out or there was none), the bit's
/// level `to`, and a new ramp of 0x3E8 ms starts. The value is `from + (to − from)·t` while
/// `t = elapsed / duration` is at most 1 (`test ah, 0x41`), else `to` (and the duration is cleared).
/// The clock is `GetTickCount` (0x53BFD0) — here the port's lamp clock in ms.
/// PORT-DEVIATION D8 (the camera followers): the follower views (chase / heli 0x461E80 / 0x4623D0, the roll-over
/// 0x461590, BlimpCam) keep an offset `eye - car` that moves once per game tick. The offset is stepped strictly
/// on the tick poses (a pure function of the tick sequence, whatever the frame rate), the draw puts the eye at
/// `lerp(prev, cur, alpha)` from the interpolated car, like every other thing D8 blends. At `alpha` 1 that is the
/// original's eye (the tick's pose + this tick's offset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CamFollow {
    /// the view the offsets belong to
    pub(crate) view: u16,
    /// the offset as of the tick before the latest
    pub(crate) prev: Vec3,
    /// the offset as of the latest tick
    pub(crate) cur: Vec3,
    /// the car's pose at the latest tick (what the update read)
    pub(crate) pose: (Vec3, Quat),
}

impl CamFollow {
    /// The state after one update that has just produced the offset `off` against the tick pose `pose`.
    /// `ticked`: the update advanced the follower by a game tick (not a frame between ticks); `fresh`: the
    /// follower jumped (a view switch, a snap, the first update) — nothing to glide from, so `prev` = `off`.
    pub(crate) fn update(old: Option<Self>, view: u16, off: Vec3, pose: (Vec3, Quat), ticked: bool, fresh: bool) -> Self {
        match old {
            Some(o) if o.view == view && !fresh => Self { view, prev: if ticked { o.cur } else { o.prev }, cur: off, pose: if ticked { pose } else { o.pose } },
            _ => Self { view, prev: off, cur: off, pose },
        }
    }

    /// The offset to draw at the fraction `alpha` of a tick (exactly `cur` at 1).
    pub(crate) fn draw_offset(&self, alpha: f32) -> Vec3 {
        if alpha >= 1.0 { self.cur } else { self.prev.lerp(self.cur, alpha.max(0.0)) }
    }
}

/// What the camera slot's per-tick update reads of one game tick (0x463C30 on `Sc64`): the
/// viewed car's pose at the end of that tick (`car+0x330` with the body lift, the matrix), the
/// car's local velocity (the follow rate, the pull-back), its half length, and the race slice
/// with the wrong-way flag (the slope lift).
#[derive(Debug, Clone, Copy)]
pub(crate) struct CamTick {
    pub(crate) tick: u64,
    pub(crate) pos: Vec3,
    pub(crate) rot: Quat,
    pub(crate) v_local: Vec3,
    pub(crate) half_z: f32,
    pub(crate) slice: usize,
    pub(crate) wrong_way: bool,
    /// the world velocity (the SplineCam's pace, 0x46398F) and `car+0x3A0` (the roll-over test, 0x463CA6)
    pub(crate) velocity: Vec3,
    pub(crate) cos_tilt: f32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct HeadRamp {
    pub(crate) flag: bool,
    pub(crate) start: f64,
    duration: f64,
    pub(crate) from: f32,
    pub(crate) to: f32,
}

impl HeadRamp {
    /// The ramp as the car's set-up leaves it (0x43AF71…0x43AFEE): the flag from the night word, the value at its level at once.
    pub(crate) fn at_start(night: bool) -> Self {
        let level = if night { 1.0 } else { 0.0 };
        Self { flag: night, from: level, to: level, ..Default::default() }
    }

    pub(crate) fn value(&mut self, bit: bool, now: f64) -> f32 {
        if self.flag != bit {
            self.flag = bit;
            if now - self.start >= self.duration {
                let cur = self.current(now);
                self.from = cur;
                self.to = if bit { 1.0 } else { 0.0 };
                self.start = now;
                self.duration = 1000.0;
            }
        }
        self.current(now)
    }

    pub(crate) fn current(&mut self, now: f64) -> f32 {
        if self.duration > 0.0 {
            let t = ((now - self.start) / self.duration) as f32;
            if t <= 1.0 {
                return self.from + (self.to - self.from) * t;
            }
            self.duration = 0.0;
        }
        self.to
    }
}

/// The look-around target of 0x4611C0 (0x4611C4…0x461220), in degrees as the word it keeps:
/// 0, then −90 with look-left (bit 0x14) and +90 with look-right (0x15, which wins); with
/// look-back (0x13) `180 − t/2`; with look-forward (0x16) `t/2` (both `cdq; sub; sar` —
/// truncated toward 0). Look-forward alone is 0, as nothing held.
pub(crate) fn look_target(left: bool, right: bool, back: bool, forward: bool) -> i16 {
    let mut t: i16 = 0;
    if left {
        t = -90;
    }
    if right {
        t = 90;
    }
    if back {
        t = 180 - t / 2;
    }
    if forward {
        t /= 2;
    }
    t
}

/// ENHANCEMENT E48: how far the car's heading must turn from the slice's perpendicular (`|forward · slice forward|`, the
/// cosine of the angle to the slice's axis) before the slope lift's side follows a flip of the wrong-way flag. 0.5 = the
/// heading 30° off the perpendicular (60° from the slice's axis either way). APPROXIMATION (not the original's: tuned on
/// the CAM-JIT2 replay, where the stuck car rocks within a few degrees of the perpendicular, and wide enough that a car
/// driven along the road — `|cos|` near 1 — and every real U-turn pass it).
pub(crate) const STEADY_SLOPE_COS: f32 = 0.5;

/// ENHANCEMENT E48: the wrong-way bit the chase / heli slope lift samples by (the step's sign, 0x461EE2…0x461EFC), given
/// the bit the original reads (`car+0xD30 > 0`), the side the lift used last (`held`, `None` = no lift run yet in this
/// slot) and the car's forward row · its slice's forward (`along`, what 0x4A7660 sets the counter by). A flip of the bit
/// is taken only once the heading clearly points along or against the slice (`|along| >= STEADY_SLOPE_COS`); in the
/// band round the perpendicular the last side is kept — so a car rocking across a slope no longer swings the eye by the
/// lift's whole clamp range (race-logic §11.2, "Consequence (CAM-JIT2)"). Idempotent for one tick's inputs (a frame
/// between two ticks re-runs it with the same ones). With E48 off the caller passes the bit through unchanged.
pub(crate) fn steady_slope_wrong(held: Option<bool>, wrong: bool, along: f32) -> bool {
    match held {
        Some(h) if h != wrong && along.abs() < STEADY_SLOPE_COS => h,
        _ => wrong,
    }
}

/// ENHANCEMENT E48: the steady slope side.
#[cfg(test)]
mod steady_slope_tests {
    use super::{STEADY_SLOPE_COS, steady_slope_wrong};

    #[test]
    fn a_flip_near_the_perpendicular_keeps_the_side() {
        // the first run takes the original's bit
        assert!(steady_slope_wrong(None, true, 0.0));
        assert!(!steady_slope_wrong(None, false, 0.0));
        // a car across the road rocking a few degrees either side of the perpendicular: the side holds
        assert!(!steady_slope_wrong(Some(false), true, -0.05));
        assert!(steady_slope_wrong(Some(true), false, 0.05));
        // the bit agreeing with the side: unchanged
        assert!(steady_slope_wrong(Some(true), true, 0.0));
        assert!(!steady_slope_wrong(Some(false), false, 0.9));
    }

    #[test]
    fn a_clear_turn_follows_the_original() {
        // heading clearly against / along the slice: the flip is taken, as the original takes it
        assert!(steady_slope_wrong(Some(false), true, -STEADY_SLOPE_COS));
        assert!(steady_slope_wrong(Some(false), true, -1.0));
        assert!(!steady_slope_wrong(Some(true), false, STEADY_SLOPE_COS));
        // a counter held over a jump (airborne, 0x4A76E5) while the car already faces along: still the original's bit
        assert!(steady_slope_wrong(Some(false), true, 0.95));
    }
}

#[cfg(test)]
mod look_tests {
    use super::look_target;

    /// 0x4611C4…0x461220: left −90, right +90 (right wins), back `180 − t/2`, forward `t/2`.
    #[test]
    fn the_four_look_bits() {
        let t = |l, r, b, f| look_target(l, r, b, f);
        assert_eq!(t(false, false, false, false), 0);
        assert_eq!(t(true, false, false, false), -90);
        assert_eq!(t(false, true, false, false), 90);
        assert_eq!(t(true, true, false, false), 90);
        assert_eq!(t(false, false, true, false), 180);
        assert_eq!(t(true, false, true, false), 225);
        assert_eq!(t(false, true, true, false), 135);
        assert_eq!(t(true, false, false, true), -45);
        assert_eq!(t(false, false, true, true), 90);
        assert_eq!(t(false, false, false, true), 0);
    }
}

/// PORT-DEVIATION D8 (camera followers): the follower state is a function of the tick sequence alone, and the
/// draw at `alpha` 1 is the tick's own offset.
#[cfg(test)]
mod follow_tests {
    use super::CamFollow;
    use glam::{Quat, Vec3};

    /// a toy follower the way the chase update steps it: `cur += (target - cur) * k` once per tick, the target
    /// turning with the car
    fn drive(frames_per_tick: &[u32]) -> (Option<CamFollow>, Vec<Vec3>) {
        let mut cur = Vec3::new(0.0, 2.0, -6.0);
        let mut f: Option<CamFollow> = None;
        let mut draws = Vec::new();
        for (tick, &frames) in frames_per_tick.iter().enumerate() {
            let yaw = 0.01 * tick as f32;
            let pose = (Vec3::new(tick as f32 * 0.5, 0.0, 0.0), Quat::from_rotation_y(yaw));
            let target = pose.1 * Vec3::new(0.0, 2.0, -6.0);
            cur += (target - cur) * 0.1;
            // the frame that holds the tick, then the frames between it and the next
            for fr in 0..frames {
                f = Some(CamFollow::update(f, 3, cur, pose, fr == 0, false));
                draws.push(f.unwrap().draw_offset(fr as f32 / frames as f32));
            }
        }
        (f, draws)
    }

    #[test]
    fn follower_state_does_not_depend_on_the_frame_rate() {
        let n = 200;
        let one = drive(&vec![1; n]);
        let two = drive(&vec![2; n]);
        let three = drive(&vec![3; n]);
        let mixed = drive(&(0..n).map(|i| [1, 2, 1, 3, 2][i % 5]).collect::<Vec<_>>());
        assert_eq!(one.0, two.0);
        assert_eq!(one.0, three.0);
        assert_eq!(one.0, mixed.0);
    }

    #[test]
    fn alpha_one_is_the_ticks_own_offset_and_alpha_zero_the_previous() {
        let (f, _) = drive(&vec![2; 50]);
        let f = f.unwrap();
        assert_eq!(f.draw_offset(1.0), f.cur);
        assert_eq!(f.draw_offset(0.0), f.prev);
        assert_ne!(f.prev, f.cur);
        let mid = f.draw_offset(0.5);
        assert!((mid - (f.prev + f.cur) * 0.5).length() < 1e-6);
    }

    #[test]
    fn a_fresh_follower_or_a_view_switch_does_not_glide() {
        let pose = (Vec3::ZERO, Quat::IDENTITY);
        let a = CamFollow::update(None, 3, Vec3::X, pose, true, false);
        assert_eq!((a.prev, a.cur), (Vec3::X, Vec3::X));
        let b = CamFollow::update(Some(a), 3, Vec3::Y, pose, true, false);
        assert_eq!((b.prev, b.cur), (Vec3::X, Vec3::Y));
        let c = CamFollow::update(Some(b), 4, Vec3::Z, pose, true, false);
        assert_eq!((c.prev, c.cur), (Vec3::Z, Vec3::Z));
        let d = CamFollow::update(Some(b), 3, Vec3::Z, pose, true, true);
        assert_eq!((d.prev, d.cur), (Vec3::Z, Vec3::Z));
        // a frame between ticks keeps the pair
        let e = CamFollow::update(Some(b), 3, Vec3::Y, pose, false, false);
        assert_eq!((e.prev, e.cur), (b.prev, b.cur));
    }
}
