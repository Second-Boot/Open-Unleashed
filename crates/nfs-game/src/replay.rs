//! Replays (`RE/notes/replay.md`, CONFIRMED unless noted).
//!
//! The original records **inputs, not state**: not a byte of position, orientation or physics state
//! is ever stored. Per human car, once per 32 Hz input frame, `Replay_recordInput` 0x4143F0
//! captures the four-byte controller packet plus three booleans, and playback
//! (`Replay_playbackInput` 0x4144B0) simply overwrites the same four bytes before the ordinary
//! local-human branch of `Car_applyInput` 0x4991E0 reads them. The replayed car keeps the normal
//! physics handler and the normal 64 Hz integrators; the AI, traffic and police are not recorded at
//! all — they are re-simulated. That only works because the simulation is a pure function of the
//! race setup, the RNG seed and the input stream (§11).
//!
//! What is ported here is the stream: the four interleaved channels, the 8-sample block, the
//! length-prefixed RLE of §3, the 102 400-byte buffer with its 128-byte head-room guard, the
//! `+0x40` steering bias that makes a zero channel-0 byte impossible, and the state machine of §1.
//! [`Replay::step`] is the hook: call it where the port latches the 32 Hz controls.
//!
//! **Not the original's `.rpl` file.** That file (§6.1) is a raw dump of the registry region
//! `0x6573E8` — 0x3E24 bytes of setup, the final tick, then the stream, 118 312 bytes exactly — and
//! reproducing it means reproducing the whole registry, which this port does not have. §14.5 says
//! to use a native format until then, so [`ReplayFile`] carries the port's own setup block and the
//! same stream, under its own extension (`.prpl`) and its own magic, so neither game can mistake
//! one for the other.

use nfs_formats::bytes::{self, Cursor};
use nfs_physics::vehicle::Controls;
mod port_file;
mod rpl;
mod bar;
pub use port_file::*;
pub use rpl::*;
pub use bar::*;

/// `0x5ED848`, `u8[0x19000]`.
pub const STREAM_LEN: usize = 0x19000;
/// `Replay_recordBlock`'s guard: `cursor + 0x80 >= 0x19000` stops recording.
pub const HEAD_ROOM: usize = 0x80;
/// Samples per flushed block; one block is 8 input frames = 16 game ticks = 0.25 s.
pub const BLOCK_SAMPLES: usize = 8;
/// The steering bias of channel 0 (`b[slot] = steer + 0x40`), which keeps the byte non-zero.
pub const STEER_BIAS: u8 = 0x40;

/// `[0x5E99F4]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 0 — recording, the buffer has room.
    Recording,
    /// 1 — recording stopped, the stream is full.
    Full,
    /// 2 — playing back.
    Playing,
    /// 3 — playback ran off the end of the stream.
    Exhausted,
}

/// The live controller packet `0x5E9664..0x5E9667` (§2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Packet {
    /// +0: bit 0 handbrake, bit 1 the second held button, bits 3..7 the command code.
    pub buttons: u8,
    /// +1: steering, −63..+63.
    pub steer: i8,
    /// +2: throttle, 0..0x7E.
    pub throttle: u8,
    /// +3: brake, 0..0x7E.
    pub brake: u8,
}

impl Packet {
    /// `Car_applyInput` 0x4992CF doubles every axis on the way into the car, so the port's controls
    /// are the packet shifted left by one.
    pub fn from_controls(c: &Controls) -> Self {
        Self {
            buttons: u8::from(c.handbrake) | (c.command << 3),
            steer: (c.steer / 2).clamp(-63, 63) as i8,
            throttle: (c.throttle >> 1).min(0x7E),
            brake: (c.brake >> 1).min(0x7E),
        }
    }
    pub fn to_controls(self) -> Controls {
        Controls {
            throttle: self.throttle << 1,
            brake: self.brake << 1,
            steer: (self.steer as i32) << 1,
            handbrake: self.buttons & 1 != 0,
            command: self.buttons >> 3,
        }
    }
}

/// The three car-info booleans that travel with a sample (§2.1): a digital axis has to be ramped,
/// an analogue one does not, so the same raw byte means different things without them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ramp {
    /// `.RAMPS`, car-info +0x14.
    pub steer: bool,
    /// `.RAMPG`, +0x18.
    pub gas: bool,
    /// `.RAMPB`, +0x1C.
    pub brake: bool,
}

/// `RLE8` 0x413C50: runs of 3 or more become `0xFF n value`, everything else is literal. `out[0]`
/// is the total length **including itself**; the original also writes a 0 terminator past the end.
pub fn rle8(src: &[u8; BLOCK_SAMPLES]) -> Vec<u8> {
    let mut out = vec![0u8; 1];
    let mut i = 0usize;
    while i < BLOCK_SAMPLES {
        let v = src[i];
        // The original counts the run by looking at src[i+1], reading one byte past the channel on
        // the last iteration (§15); the count it produces for the bytes inside the channel is the
        // same, so the port stops at the boundary.
        let mut run = 0usize;
        loop {
            run += 1;
            i += 1;
            if i >= BLOCK_SAMPLES || src[i] != v {
                break;
            }
        }
        if run >= 3 {
            out.extend_from_slice(&[0xFF, run as u8, v]);
        } else {
            out.extend(std::iter::repeat_n(v, run));
        }
    }
    out[0] = out.len() as u8;
    out
}

/// The inverse of [`rle8`] (`Replay_readBlock` 0x4141A0's inner loop). Returns the decoded channel
/// and how many bytes of `src` were consumed.
pub fn unrle8(src: &[u8]) -> Option<([u8; BLOCK_SAMPLES], usize)> {
    let len = *src.first()? as usize;
    if len < 1 || len > src.len() {
        return None;
    }
    let mut out = [0u8; BLOCK_SAMPLES];
    let (mut q, mut i) = (0usize, 1usize);
    while i < len && q < BLOCK_SAMPLES {
        if src[i] == 0xFF {
            let (n, v) = (*src.get(i + 1)? as usize, *src.get(i + 2)?);
            for _ in 0..n.min(BLOCK_SAMPLES - q) {
                out[q] = v;
                q += 1;
            }
            i += 3;
        } else {
            out[q] = src[i];
            q += 1;
            i += 1;
        }
    }
    Some((out, len))
}

/// One human player's recorder/player.
#[derive(Debug, Clone)]
pub struct Replay {
    pub mode: Mode,
    /// `0x5ED848`.
    stream: Vec<u8>,
    /// `[0x5E99F8]` / `[0x5E99FC]`.
    write: usize,
    read: usize,
    /// `0x606880 + p*0x20`: four channels of eight samples.
    block: [u8; 4 * BLOCK_SAMPLES],
    /// `[0x5E9A00 + p*4]`, 0..7.
    slot: usize,
    /// `[0x606A80]` — the tick recording stopped at, i.e. the replay's length.
    pub final_tick: u64,
    /// The flags the last sample carried — recorded or played back. Either way they are what
    /// car-info `+0x14/+0x18/+0x1C` hold at the save: 0x4143F0 reads them from there and 0x4144B0
    /// writes them there (0x414546…0x4145A3).
    pub ramp: Ramp,
    /// Bit 1 of the last sample's buttons byte — the horn (`car+0xD86`), recorded or played back.
    pub horn: bool,
    /// The other human players' own state (`0x606880 + p·0x20`, `[0x5E9A00 + p·4]`), players
    /// `1 …` — the stream is shared, the block and the slot are per player (`replay.md` §4, §18.15):
    /// an input-exchange race has one human car per player and records every one.
    others: Vec<Lane>,
}

/// One player's part of the recorder: the 32-byte block being filled or read, the slot in it, the flags.
#[derive(Debug, Clone, Default)]
struct Lane {
    block: [u8; 4 * BLOCK_SAMPLES],
    slot: usize,
    ramp: Ramp,
}

impl Default for Replay {
    fn default() -> Self {
        Self::new()
    }
}

impl Replay {
    pub fn new() -> Self {
        Self { mode: Mode::Recording, stream: vec![0; STREAM_LEN], write: 0, read: 0, block: [0; 32], slot: 0, final_tick: 0, ramp: Ramp::default(), horn: false, others: Vec::new() }
    }

    /// A replay loaded for playback. The loaded bytes count as written, so [`Replay::stream`]
    /// hands them back: the de-init save 0x413FD0 dumps the buffer whatever the mode, and after a
    /// playback that is the stream it played.
    pub fn playing(stream: Vec<u8>, final_tick: u64) -> Self {
        let mut s = stream;
        let write = s.len().min(STREAM_LEN);
        s.resize(STREAM_LEN, 0);
        Self { mode: Mode::Playing, stream: s, write, read: 0, block: [0; 32], slot: 0, final_tick, ramp: Ramp::default(), horn: false, others: Vec::new() }
    }

    /// `Replay_startRace` 0x413EA0: while recording, clear the buffer and both cursors; while
    /// playing, only the read side is rewound. Note the original does **not** put an overflowed
    /// recording back into mode 0 here (§1).
    pub fn start_race(&mut self) {
        match self.mode {
            Mode::Recording | Mode::Full => {
                self.stream.iter_mut().for_each(|b| *b = 0);
                self.write = 0;
            }
            _ => {}
        }
        self.read = 0;
        self.slot = 0;
        self.block = [0; 32];
        self.others.iter_mut().for_each(|l| *l = Lane::default());
    }

    /// The session loop's turn to the automatic replay (0x4B6EF4…0x4B6F18): `REPLAY = 2`,
    /// `[0x5E99F4] = 2`, back to 0x4B6D9F — the buffer is kept as it was recorded (or as far as it
    /// filled), and the race's restart, [`Replay::start_race`] (0x413EA0), rewinds only the read
    /// side. The samples of a block never flushed are not in the stream, as in the original.
    pub fn replay_in_place(&mut self) {
        self.mode = Mode::Playing;
    }

    pub fn stream(&self) -> &[u8] {
        &self.stream[..self.write]
    }
    pub fn written(&self) -> usize {
        self.write
    }

    /// The hook. During recording it stores `controls` and hands them straight back; during
    /// playback it returns the recorded packet instead. `tick` is the current 64 Hz game tick and
    /// is only used to remember where an overflowing recording stopped.
    ///
    /// `horn` is the horn button (bit 1 of the packet's byte 0, `C1_HORN` read > 0x40 at
    /// 0x412FC5…0x41300B): `Controls` has no field for it, so it travels beside. Recording stores
    /// it with the sample like the original's whole-byte copy (0x4143F0 reads `[0x5E9664]`);
    /// playback leaves the stream's in [`Replay::horn`].
    pub fn step(&mut self, controls: Controls, horn: bool, ramp: Ramp, tick: u64) -> Controls {
        match self.mode {
            Mode::Recording | Mode::Full => {
                let mut p = Packet::from_controls(&controls);
                p.buttons |= u8::from(horn) << 1;
                self.horn = horn;
                self.record(p, ramp, tick);
                controls
            }
            Mode::Playing | Mode::Exhausted => {
                let p = self.playback();
                self.horn = p.buttons & 2 != 0;
                p.to_controls()
            }
        }
    }

    /// Player `p`'s lane made the current one (or put back): the per-player block, slot and flags
    /// swap with the ones the single-player methods work on. Player 0 is the current lane already.
    fn swap_lane(&mut self, p: usize) {
        if p == 0 {
            return;
        }
        while self.others.len() < p {
            self.others.push(Lane::default());
        }
        let l = &mut self.others[p - 1];
        std::mem::swap(&mut self.block, &mut l.block);
        std::mem::swap(&mut self.slot, &mut l.slot);
        std::mem::swap(&mut self.ramp, &mut l.ramp);
    }

    /// **`Replay_recordInput` 0x4143F0 for player `p`** (`car+0x524`): every human car's hook records into
    /// its own block of the shared stream (the packet sits at `0x606880 + p·0x20`, its slot at
    /// `[0x5E9A00 + p·4]`); a block is flushed when the player's slot reaches 8, so the players' blocks
    /// interleave in the order the cars' hooks run.
    pub fn record_player(&mut self, p: usize, packet: Packet, ramp: Ramp, tick: u64) {
        self.swap_lane(p);
        self.record(packet, ramp, tick);
        self.swap_lane(p);
    }

    /// **`Replay_playbackInput` 0x4144B0 for player `p`**: the block is read when the player's slot is 0,
    /// from wherever the shared stream's cursor stands.
    pub fn playback_player(&mut self, p: usize) -> Packet {
        self.swap_lane(p);
        let out = self.playback();
        self.swap_lane(p);
        out
    }

    /// The `.RAMP*` flags of player `p`'s last sample.
    pub fn player_ramp(&self, p: usize) -> Ramp {
        if p == 0 { self.ramp } else { self.others.get(p - 1).map_or_else(Ramp::default, |l| l.ramp) }
    }

    /// `Replay_recordInput` 0x4143F0.
    pub fn record(&mut self, p: Packet, ramp: Ramp, tick: u64) {
        self.ramp = ramp;
        let s = self.slot;
        self.block[s] = (p.steer as i16 + STEER_BIAS as i16) as u8 | if ramp.steer { 0x80 } else { 0 };
        self.block[s + 8] = p.throttle | if ramp.gas { 0x80 } else { 0 };
        self.block[s + 16] = p.brake | if ramp.brake { 0x80 } else { 0 };
        self.block[s + 24] = p.buttons;
        self.slot += 1;
        if self.slot == BLOCK_SAMPLES {
            self.slot = 0;
            self.flush(tick);
        }
    }

    /// `Replay_recordBlock` 0x414060: channel 0 raw, channels 1..3 RLE'd, with the head-room guard
    /// that stops recording. The guard does not look at the mode: **every** refused flush writes
    /// `[0x5E99F4] = 1` and `[0x606A80] = [0x606AC4]` (0x414076…0x414086), so while the stream is
    /// full the final tick keeps following the block flushes, and the save (0x413FD0, which only
    /// takes the clock in mode 0) stores the tick of the last refused block. (history: `game-history.md` §20.1)
    fn flush(&mut self, tick: u64) {
        if self.write + HEAD_ROOM >= STREAM_LEN {
            self.mode = Mode::Full;
            self.final_tick = tick;
            return;
        }
        let w = self.write;
        self.stream[w..w + BLOCK_SAMPLES].copy_from_slice(&self.block[..BLOCK_SAMPLES]);
        self.write += BLOCK_SAMPLES;
        for c in 1..4 {
            let mut ch = [0u8; BLOCK_SAMPLES];
            ch.copy_from_slice(&self.block[c * BLOCK_SAMPLES..(c + 1) * BLOCK_SAMPLES]);
            let enc = rle8(&ch);
            let w = self.write;
            self.stream[w..w + enc.len()].copy_from_slice(&enc);
            self.write += enc.len();
        }
    }

    /// `Replay_playbackInput` 0x4144B0.
    pub fn playback(&mut self) -> Packet {
        if self.slot == 0 {
            // A recorded channel-0 byte is never zero (the +0x40 bias), so a zero is the end.
            if self.stream.get(self.read).copied().unwrap_or(0) == 0 {
                self.mode = Mode::Exhausted;
            } else {
                self.read_block();
            }
        }
        let out = if self.mode == Mode::Playing {
            let s = self.slot;
            self.ramp = Ramp { steer: self.block[s] & 0x80 != 0, gas: self.block[s + 8] & 0x80 != 0, brake: self.block[s + 16] & 0x80 != 0 };
            self.block[s] &= 0x7F;
            self.block[s + 8] &= 0x7F;
            self.block[s + 16] &= 0x7F;
            Packet {
                steer: (self.block[s] as i16 - STEER_BIAS as i16) as i8,
                throttle: self.block[s + 8],
                brake: self.block[s + 16],
                buttons: self.block[s + 24],
            }
        } else {
            // Mode 3: coast, no input at all.
            Packet::default()
        };
        self.slot = (self.slot + 1) % BLOCK_SAMPLES;
        out
    }

    /// `Replay_readBlock` 0x4141A0.
    fn read_block(&mut self) {
        let r = self.read;
        if r + BLOCK_SAMPLES > self.stream.len() {
            self.mode = Mode::Exhausted;
            return;
        }
        self.block[..BLOCK_SAMPLES].copy_from_slice(&self.stream[r..r + BLOCK_SAMPLES]);
        self.read += BLOCK_SAMPLES;
        for c in 1..4 {
            let Some((ch, used)) = unrle8(&self.stream[self.read..]) else {
                self.mode = Mode::Exhausted;
                return;
            };
            self.block[c * BLOCK_SAMPLES..(c + 1) * BLOCK_SAMPLES].copy_from_slice(&ch);
            self.read += used;
        }
    }
}

/// Playback speed `[0x606864]` (§5.1): the original decimates **ticks**, it never scales `dt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    /// 0 — tick on even ticks only.
    Half,
    /// 1 — tick every fourth.
    Quarter,
    /// 2 — normal.
    Normal,
    /// 3 — two game ticks per loop iteration.
    Double,
}

impl Speed {
    /// How many game ticks this loop iteration runs at tick counter `t` (0 = render only).
    pub fn ticks_at(self, t: u64) -> u32 {
        match self {
            Speed::Half => u32::from(t.is_multiple_of(2)),
            Speed::Quarter => u32::from(t.is_multiple_of(4)),
            Speed::Normal => 1,
            Speed::Double => 2,
        }
    }
    /// The camera lag coefficient that goes with it (0x464D7E): 0.01 normal and double, 0.005 half,
    /// 0.0025 quarter.
    pub fn camera_lag(self) -> f32 {
        match self {
            Speed::Half => 0.005,
            Speed::Quarter => 0.0025,
            _ => 0.01,
        }
    }
}

/// The nine cycleable camera ids of §8 (`0x5CC654`); 0x14 is the track-side "TV" mode and 0x0B is
/// skidpad-only.
pub const CAMERA_IDS: [u8; 9] = [0x14, 0x0A, 0x0B, 0x08, 0x09, 0x06, 0x04, 0x0F, 0x00];

/// Applying a cycle entry, 0x414953…0x414ACD: **0x14** is the track-side "TV" camera only while
/// the track carries camera nodes (`0x46D960()`), and **id 3** when it carries none; every other
/// id goes through unchanged.
pub fn apply_camera(id: u8, has_camera_nodes: bool) -> u8 {
    if id == 0x14 && !has_camera_nodes { 3 } else { id }
}

/// Stepping the cycle, command 8 (0x414901…0x414ACD): `idx = (idx + 1) % 9`, and when the new
/// entry is **0x0B `SplineCam`** the name `TRACK_NAME [0x657444]` is compared with `"skidpad"`
/// (`_stricmp` 0x5AE3C0 at 0x4149A3): **equal** steps the index once more (0x4149B3…0x4149C4),
/// **different** keeps 0x0B (`jne 0x414AB7`). So 0x0B is skipped *on* skidpad and offered on every
/// other track. (history: `game-history.md` §20.2)
pub fn next_camera(index: usize, is_skidpad: bool) -> usize {
    let n = CAMERA_IDS.len();
    let mut i = (index + 1) % n;
    if CAMERA_IDS[i] == 0x0B && is_skidpad {
        i = (i + 1) % n;
    }
    i
}

/// The end of a playback, 0x415CB3…0x415CE2 in `RaceFrame`: once the stream has run out
/// (`[0x5E99F4] == 3`) the race is over as soon as `gGameTick [0x606AC4] > 0x40`
/// (`cmp …, 0x40 ; jle` skips) — `[0x606A8C] = 1`, `REPLAY = 3`. The 64 is an absolute tick of the
/// race, not a grace period after the stream ends. (history: `game-history.md` §20.3)
pub const END_MIN_TICK: u64 = 0x40;

/// Whether a playback in `mode` at game tick `tick` is over (0x415CB3).
pub fn playback_over(mode: Mode, tick: u64) -> bool {
    mode == Mode::Exhausted && tick > END_MIN_TICK
}

// ---------------------------------------------------------------------------------------------
// The port's replay file — NOT the original's `.rpl` (see the module docs and notes §6.1/§14.5)
// ---------------------------------------------------------------------------------------------

// ---------------------------------------------------------------------------------------------
// The original's `.rpl` (§6.1 + §16)
// ---------------------------------------------------------------------------------------------

// -------------------------------------------------------------------------------------------------
// `HReplay`, the control bar (`RE/notes/hud.md` §5.2)
// -------------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests;
