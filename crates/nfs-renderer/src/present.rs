//! PORT-DEVIATION D63 (the race panel), PLATFORM GLUE: what the window's swap chain does with the frames the game draws. The original
//! has no such numbers (Direct3D 7 flips a full-screen surface); the panel shows them next to the frames drawn, because a present mode
//! that replaces a queued frame (`mailbox`) or a compositor that cannot take every frame lets the screen show fewer frames than the game
//! draws.
//!
//! * **The present mode in effect**: the one the surface was last configured with, its `Auto` values resolved as wgpu-core resolves them
//!   (`validate_surface_configuration`: `AutoVsync` = `FifoRelaxed`, else `Fifo`; `AutoNoVsync` = `Immediate`, `Mailbox`, `Fifo`). On
//!   Metal `Fifo` / `Immediate` are the `CAMetalLayer`'s `displaySyncEnabled` on / off (wgpu-hal's Metal surface offers no other).
//! * **The frames shown a second**, where the backend reports when each frame reached the screen:
//!   * Metal: every drawable the layer hands out gets a presented handler (`MTLDrawable addPresentedHandler:`, macOS 10.15.4); its
//!     `presentedTime` is the host time the frame was shown, `0` when the frame was never shown (dropped). The drawable is reached by
//!     giving the window's `CAMetalLayer` (wgpu-hal's `render_layer`; raw-window-metal's `RawWindowMetalLayer`) a subclass of its class whose `nextDrawable` calls the layer's own and
//!     adds the handler (wgpu keeps the drawable private); done the first time the panel opens, never otherwise.
//!   * Vulkan with `VK_GOOGLE_display_timing` (the device feature is requested where the adapter has it): each present while the panel is
//!     open carries an id (`set_next_present_time`, no target time), and after it `vkGetPastPresentationTimingGOOGLE` is read into a fixed
//!     buffer; each entry's `actualPresentTime` is a frame the screen showed.
//!   * Any backend: a frame the surface gave no image for (`Occluded`: a hidden or covered window on macOS; `Timeout`) is not presented;
//!     with no presentation reported lately and such a frame in the last second, the count is 0.
//!   * Direct3D 12 / DXGI, GL, and Vulkan without the extension (or with a DXGI swap chain): unknown, the panel shows `-`.
//!     DXGI's `GetFrameStatistics` gives the last present on screen at the last vblank, not each shown frame, and cannot be run here.
//!
//! Nothing here runs while the panel is closed (the Metal subclass's `nextDrawable` then costs one atomic load), nothing allocates a frame,
//! nothing waits for the GPU or the display; the simulation and the original's draw never read any of it.

// iOS (the private phone build): no backend reports the frames shown there (the panel has no key on a phone), so the ring and its
// reporters stay unused
#![cfg_attr(target_os = "ios", allow(dead_code))]

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// The presentation times kept: about two seconds at 120 Hz.
const RING: usize = 256;
/// The span the shown frames are counted over.
const WINDOW: f64 = 1.0;
/// Without a report for this long the count is unknown (the panel shows `-`), not the last one.
const STALE: Duration = Duration::from_millis(1500);

/// The times (seconds, the backend's own clock) at which frames reached the screen, newest last.
#[derive(Debug, Clone)]
pub(crate) struct Ring {
    times: [f64; RING],
    len: usize,
    head: usize,
    newest: f64,
    /// frames the backend reported as never shown
    dropped: u64,
}

impl Ring {
    pub(crate) const fn new() -> Self {
        Self { times: [0.0; RING], len: 0, head: 0, newest: f64::NEG_INFINITY, dropped: 0 }
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::new();
    }

    /// A frame shown at `t`. A time not after the newest is a second report of a frame already counted (or of one the same refresh
    /// replaced): not a frame of its own.
    pub(crate) fn push(&mut self, t: f64) {
        if !t.is_finite() || t <= self.newest {
            return;
        }
        self.newest = t;
        self.times[self.head] = t;
        self.head = (self.head + 1) % RING;
        self.len = (self.len + 1).min(RING);
    }

    pub(crate) fn drop_one(&mut self) {
        self.dropped += 1;
    }

    /// The frames shown a second over the second up to the newest one: the frames in it less one over the time from the first of them
    /// to the newest (a plain count reads one high or low as the second's edge falls before or after a frame: 121 at 120 Hz); `None`
    /// until the kept times reach a full second back (a part of a second would not be the last second's rate).
    pub(crate) fn shown_fps(&self) -> Option<f32> {
        if self.len < 2 {
            return None;
        }
        let from = self.newest - WINDOW;
        let (mut n, mut first, mut oldest) = (0u32, f64::INFINITY, f64::INFINITY);
        for &t in &self.times[..self.len] {
            oldest = oldest.min(t);
            if t > from {
                n += 1;
                first = first.min(t);
            }
        }
        if oldest > from {
            return None;
        }
        let span = self.newest - first;
        Some(if n >= 2 && span > 0.0 { ((n - 1) as f64 / span) as f32 } else { n as f32 })
    }
}

struct Shared {
    ring: Ring,
    last_report: Option<Instant>,
    /// the last frame the surface gave no image for (an occluded or hidden window, a timeout): nothing was presented
    last_skip: Option<Instant>,
    /// the backend reports presentations (Metal hooked, or a Vulkan device with the extension)
    source: Option<&'static str>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { ring: Ring::new(), last_report: None, last_skip: None, source: None });
/// The present mode in effect, [`mode_code`] (0 = not configured yet).
static MODE: AtomicU8 = AtomicU8::new(0);

/// What the panel shows of the presentation.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PresentStats {
    /// the present mode the surface is configured with, its `Auto` value resolved
    pub mode: Option<wgpu::PresentMode>,
    /// the frames the screen showed in the last second; `None` = the backend cannot tell (or no report has come)
    pub shown_fps: Option<f32>,
    /// what the count comes from (`None` = nothing on this backend)
    pub source: Option<&'static str>,
    /// frames the backend reported as never shown since the panel opened (Metal only; 0 elsewhere)
    pub dropped: u64,
    /// diagnostics (Metal): drawables given the presented handler, and the handler's calls, since the start
    pub reports: (u64, u64),
}

/// The panel's presentation numbers.
pub fn present_stats() -> PresentStats {
    let mode = mode_from_code(MODE.load(Relaxed));
    let Ok(s) = SHARED.lock() else { return PresentStats { mode, ..Default::default() } };
    let fresh = s.last_report.is_some_and(|t| t.elapsed() < STALE);
    // no frame reached the screen lately and the surface is refusing images (an occluded or hidden window): none is shown, on any
    // backend
    let refused = !fresh && s.last_skip.is_some_and(|t| t.elapsed() < Duration::from_secs(1));
    #[cfg(target_os = "macos")]
    let reports = (metal::HOOKED.load(Relaxed), metal::CALLED.load(Relaxed));
    #[cfg(not(target_os = "macos"))]
    let reports = (0, 0);
    PresentStats { mode, shown_fps: if fresh { s.ring.shown_fps() } else if refused { Some(0.0) } else { None }, source: s.source, dropped: s.ring.dropped, reports }
}

/// The name of a present mode as the panel writes it.
pub fn present_mode_name(m: wgpu::PresentMode) -> &'static str {
    match m {
        wgpu::PresentMode::Fifo => "fifo",
        wgpu::PresentMode::FifoRelaxed => "fifo-relaxed",
        wgpu::PresentMode::Mailbox => "mailbox",
        wgpu::PresentMode::Immediate => "immediate",
        wgpu::PresentMode::AutoVsync => "auto-vsync",
        wgpu::PresentMode::AutoNoVsync => "auto-novsync",
    }
}

/// The mode a configuration asking for `asked` gets on a surface offering `offered` (wgpu-core 30's `validate_surface_configuration`).
pub(crate) fn resolve(asked: wgpu::PresentMode, offered: &[wgpu::PresentMode]) -> wgpu::PresentMode {
    use wgpu::PresentMode as P;
    if offered.contains(&asked) {
        return asked;
    }
    let fallbacks: &[P] = match asked {
        P::AutoVsync => &[P::FifoRelaxed, P::Fifo],
        P::AutoNoVsync => &[P::Immediate, P::Mailbox, P::Fifo],
        _ => return asked,
    };
    fallbacks.iter().copied().find(|m| offered.contains(m)).unwrap_or(P::Fifo)
}

fn mode_code(m: wgpu::PresentMode) -> u8 {
    match m {
        wgpu::PresentMode::Fifo => 1,
        wgpu::PresentMode::FifoRelaxed => 2,
        wgpu::PresentMode::Mailbox => 3,
        wgpu::PresentMode::Immediate => 4,
        wgpu::PresentMode::AutoVsync => 5,
        wgpu::PresentMode::AutoNoVsync => 6,
    }
}

fn mode_from_code(c: u8) -> Option<wgpu::PresentMode> {
    Some(match c {
        1 => wgpu::PresentMode::Fifo,
        2 => wgpu::PresentMode::FifoRelaxed,
        3 => wgpu::PresentMode::Mailbox,
        4 => wgpu::PresentMode::Immediate,
        5 => wgpu::PresentMode::AutoVsync,
        6 => wgpu::PresentMode::AutoNoVsync,
        _ => return None,
    })
}

/// The surface was configured asking for `asked`.
pub(crate) fn set_mode(asked: wgpu::PresentMode, offered: &[wgpu::PresentMode]) {
    MODE.store(mode_code(resolve(asked, offered)), Relaxed);
}

/// The panel opened or closed: the count starts over.
pub(crate) fn reset() {
    if let Ok(mut s) = SHARED.lock() {
        s.ring.clear();
        s.last_report = None;
        s.last_skip = None;
    }
}

fn set_source(src: &'static str) {
    if let Ok(mut s) = SHARED.lock() {
        s.source = Some(src);
    }
}

/// The surface gave no image for the frame (`Occluded` / `Timeout`): it is drawn by the game but never presented.
pub(crate) fn not_presented() {
    if crate::prof::live()
        && let Ok(mut s) = SHARED.lock()
    {
        s.last_skip = Some(Instant::now());
    }
}

/// A report from the backend: a frame shown at `t` seconds (its own clock), or one never shown (`None`).
fn report(t: Option<f64>) {
    if let Ok(mut s) = SHARED.lock() {
        match t {
            Some(t) => s.ring.push(t),
            None => s.ring.drop_one(),
        }
        s.last_report = Some(Instant::now());
    }
}

/// The render thread's side: hooks the backend's presentation reports around each present while the panel is open.
#[derive(Default)]
pub(crate) struct Presenter {
    #[cfg(target_os = "macos")]
    metal_tried: bool,
    #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
    vk: Option<vk_timing::VkTiming>,
}

impl Presenter {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        #[allow(unused_mut)]
        let mut p = Self::default();
        #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
        {
            p.vk = vk_timing::VkTiming::new(device);
            if p.vk.is_some() {
                set_source("VK_GOOGLE_display_timing");
            }
        }
        let _ = device;
        p
    }

    /// Before the frame's surface texture is taken.
    pub(crate) fn before_acquire(&mut self, surface: &wgpu::Surface<'static>) {
        if !crate::prof::live() {
            return;
        }
        #[cfg(target_os = "macos")]
        if !self.metal_tried {
            self.metal_tried = true;
            if metal::install(surface) {
                set_source("Metal presentedTime");
            }
        }
        let _ = surface;
    }

    /// Just before `Queue::present`.
    pub(crate) fn before_present(&mut self, surface: &wgpu::Surface<'static>) {
        #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
        if crate::prof::live()
            && let Some(vk) = self.vk.as_mut()
        {
            vk.tag_next(surface);
        }
        let _ = surface;
    }

    /// Just after `Queue::present`.
    pub(crate) fn after_present(&mut self) {
        #[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
        if crate::prof::live()
            && let Some(vk) = self.vk.as_mut()
        {
            vk.read_past();
        }
    }
}

#[cfg(target_os = "macos")]
mod metal {
    //! The `CAMetalLayer` subclass whose `nextDrawable` adds the presented handler (see the module's head).
    use block2::RcBlock;
    use objc2::runtime::{AnyClass, AnyObject, ClassBuilder, Sel};
    use objc2::{msg_send, sel};
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU8, AtomicU64, Ordering::Relaxed};

    /// The layer's own class (the subclass's superclass), set once.
    static BASE: OnceLock<&'static AnyClass> = OnceLock::new();
    static SUBCLASS: OnceLock<Option<&'static AnyClass>> = OnceLock::new();
    /// the drawables answer `addPresentedHandler:` (0 = not asked yet, 1 = yes, 2 = no)
    static HANDLER_OK: AtomicU8 = AtomicU8::new(0);
    /// diagnostics: drawables given the handler, handler calls
    pub(super) static HOOKED: AtomicU64 = AtomicU64::new(0);
    pub(super) static CALLED: AtomicU64 = AtomicU64::new(0);

    thread_local! {
        /// One block for every drawable: the drawable copies it, which for a heap block is a retain, not an allocation.
        static ON_PRESENTED: RcBlock<dyn Fn(*mut AnyObject)> = RcBlock::new(|d: *mut AnyObject| {
            // SAFETY: Metal calls the handler with the drawable that was presented (or dropped)
            CALLED.fetch_add(1, Relaxed);
            let Some(d) = (unsafe { d.as_ref() }) else { return };
            let t: f64 = unsafe { msg_send![d, presentedTime] };
            super::report((t > 0.0).then_some(t));
        });
    }

    /// The subclass's `nextDrawable`: the layer's own, then (panel open) the handler on the drawable it returned.
    unsafe extern "C-unwind" fn next_drawable(this: *mut AnyObject, _cmd: Sel) -> *mut AnyObject {
        let (Some(base), Some(this)) = (BASE.get(), unsafe { this.as_ref() }) else { return std::ptr::null_mut() };
        // SAFETY: `this` is the layer whose class is a subclass of `base` (a `CAMetalLayer`); the drawable is returned autoreleased,
        // as the layer's own method returns it
        let d: *mut AnyObject = unsafe { msg_send![super(this, base), nextDrawable] };
        if crate::prof::live()
            && let Some(dr) = unsafe { d.as_ref() }
        {
            let ok = match HANDLER_OK.load(Relaxed) {
                0 => {
                    let yes: bool = unsafe { msg_send![dr, respondsToSelector: sel!(addPresentedHandler:)] };
                    HANDLER_OK.store(if yes { 1 } else { 2 }, Relaxed);
                    if !yes {
                        tracing::info!("race panel: the drawables have no presented handler (macOS before 10.15.4): frames shown unknown");
                    }
                    yes
                }
                v => v == 1,
            };
            if ok {
                HOOKED.fetch_add(1, Relaxed);
                ON_PRESENTED.with(|b| {
                    let _: () = unsafe { msg_send![dr, addPresentedHandler: &**b] };
                });
            }
        }
        d
    }

    /// Give the surface's layer the subclass (once). `false` = not a Metal surface, or the layer is not a `CAMetalLayer`.
    pub(super) fn install(surface: &wgpu::Surface<'static>) -> bool {
        // SAFETY: the hal surface is only read for its layer; the guard is dropped before the frame's acquire
        let Some(hal) = (unsafe { surface.as_hal::<wgpu::hal::api::Metal>() }) else { return false };
        let layer = hal.render_layer().lock();
        let obj: &AnyObject = &layer;
        let class = obj.class();
        if SUBCLASS.get().copied().flatten().is_some_and(|sub| std::ptr::eq(sub, class)) {
            return true;
        }
        // a `CAMetalLayer` or a subclass of it (raw-window-metal's `RawWindowMetalLayer`)
        let metal_layer = AnyClass::get(c"CAMetalLayer");
        let mut k = Some(class);
        while let Some(c) = k
            && !metal_layer.is_some_and(|m| std::ptr::eq(m, c))
        {
            k = c.superclass();
        }
        if k.is_none() {
            tracing::info!(class = ?class.name(), "race panel: the window's layer is not a CAMetalLayer, frames shown unknown");
            return false;
        }
        let base = *BASE.get_or_init(|| class);
        if !std::ptr::eq(base, class) {
            tracing::info!(class = ?class.name(), "race panel: the window's layer is of another class than the one hooked first, frames shown unknown");
            return false;
        }
        let sub = *SUBCLASS.get_or_init(|| {
            let mut b = ClassBuilder::new(c"OpenUnleashedPresentStatsLayer", class)?;
            // SAFETY: the signature is `nextDrawable`'s (`- (id<CAMetalDrawable>)nextDrawable`)
            unsafe { b.add_method(sel!(nextDrawable), next_drawable as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject) };
            Some(b.register())
        });
        let Some(sub) = sub else { return false };
        // SAFETY: the subclass adds no instance variables and only overrides `nextDrawable` with a method that calls the layer's own;
        // the render thread is the one that takes the drawables, so no `nextDrawable` runs meanwhile
        unsafe { AnyObject::set_class(obj, sub) };
        tracing::info!("race panel: the window's CAMetalLayer reports each frame's presented time (D63)");
        true
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "android", target_os = "freebsd"))]
mod vk_timing {
    //! `VK_GOOGLE_display_timing` through wgpu-hal's Vulkan surface and device (see the module's head).
    use ash::vk;

    /// The past timings read at most per call (more wait for the next frame's read).
    const BATCH: usize = 16;

    pub(super) struct VkTiming {
        device: vk::Device,
        get_past: vk::PFN_vkGetPastPresentationTimingGOOGLE,
        swapchain: vk::SwapchainKHR,
        next_id: u32,
        buf: [vk::PastPresentationTimingGOOGLE; BATCH],
    }

    impl VkTiming {
        pub(super) fn new(device: &wgpu::Device) -> Option<Self> {
            if !device.features().contains(wgpu::Features::VULKAN_GOOGLE_DISPLAY_TIMING) {
                return None;
            }
            // SAFETY: the raw device is only used to load the extension's functions; the guard is dropped at once
            let hal = unsafe { device.as_hal::<wgpu::hal::api::Vulkan>() }?;
            let ext = ash::google::display_timing::Device::new(hal.shared_instance().raw_instance(), hal.raw_device());
            tracing::info!("race panel: VK_GOOGLE_display_timing on, frames shown from the past presentation timings (D63)");
            Some(Self { device: hal.raw_device().handle(), get_past: ext.fp().get_past_presentation_timing_google, swapchain: vk::SwapchainKHR::null(), next_id: 0, buf: [vk::PastPresentationTimingGOOGLE::default(); BATCH] })
        }

        /// Give the next present an id (no target time: the present is not held back).
        pub(super) fn tag_next(&mut self, surface: &wgpu::Surface<'static>) {
            // SAFETY: the hal surface is only used for its swap chain handle and the next present's timing; the guard is dropped
            // before the present
            let Some(hal) = (unsafe { surface.as_hal::<wgpu::hal::api::Vulkan>() }) else { return };
            // a DXGI swap chain or an unconfigured surface has no native one (`set_next_present_time` would panic)
            let Some(sc) = hal.raw_native_swapchain() else {
                self.swapchain = vk::SwapchainKHR::null();
                return;
            };
            self.next_id = self.next_id.wrapping_add(1).max(1);
            hal.set_next_present_time(vk::PresentTimeGOOGLE { present_id: self.next_id, desired_present_time: 0 });
            self.swapchain = sc;
        }

        /// Read the timings of the presents that have reached the screen since the last read.
        pub(super) fn read_past(&mut self) {
            if self.swapchain == vk::SwapchainKHR::null() {
                return;
            }
            for _ in 0..4 {
                let mut n = BATCH as u32;
                // SAFETY: the swap chain is the surface's current one (the render thread configures it and presents to it, and this
                // runs right after its present on the same thread); the buffer holds `n` entries
                let r = unsafe { (self.get_past)(self.device, self.swapchain, &mut n, self.buf.as_mut_ptr()) };
                if r != vk::Result::SUCCESS && r != vk::Result::INCOMPLETE {
                    return;
                }
                for e in &self.buf[..(n as usize).min(BATCH)] {
                    if e.actual_present_time > 0 {
                        super::report(Some(e.actual_present_time as f64 * 1.0e-9));
                    }
                }
                if r != vk::Result::INCOMPLETE {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rate as the panel writes it (whole frames).
    fn rounded(r: &Ring) -> Option<f32> {
        r.shown_fps().map(|v| (v * 100.0).round() / 100.0)
    }

    #[test]
    fn jitter_at_the_seconds_edge_does_not_add_a_frame() {
        // 120 Hz with ±0.3 ms of jitter: 121 times can fall inside one second, the rate is still 120
        let mut r = Ring::new();
        for k in 0..=240 {
            let j = if k % 2 == 0 { 0.0003 } else { -0.0003 };
            r.push(k as f64 / 120.0 + j);
        }
        let v = r.shown_fps().unwrap();
        assert!((v - 120.0).abs() < 0.5, "{v}");
    }

    #[test]
    fn one_frame_in_the_last_second() {
        let mut r = Ring::new();
        r.push(0.0);
        r.push(2.0);
        assert_eq!(r.shown_fps(), Some(1.0));
    }

    #[test]
    fn a_steady_rate_is_counted_over_one_second() {
        let mut r = Ring::new();
        for k in 0..=90 {
            r.push(100.0 + k as f64 / 60.0);
        }
        assert_eq!(rounded(&r), Some(60.0));
    }

    #[test]
    fn less_than_a_second_of_reports_is_unknown() {
        let mut r = Ring::new();
        for k in 0..30 {
            r.push(5.0 + k as f64 / 60.0);
        }
        assert_eq!(r.shown_fps(), None);
    }

    #[test]
    fn a_repeated_or_older_time_is_not_a_frame() {
        let mut r = Ring::new();
        for k in 0..=40 {
            let t = k as f64 / 20.0;
            r.push(t);
            r.push(t);
            r.push(t - 0.001);
        }
        assert_eq!(rounded(&r), Some(20.0));
    }

    #[test]
    fn the_ring_keeps_the_newest_times() {
        // 2000 frames at 144 Hz overrun the ring several times; the count is still the last second's
        let mut r = Ring::new();
        for k in 0..2000 {
            r.push(k as f64 / 144.0);
        }
        assert_eq!(rounded(&r), Some(144.0));
        // then the screen shows only every third frame (48 a second)
        let t0 = 2000.0 / 144.0;
        for k in 1..=200 {
            r.push(t0 + k as f64 / 48.0);
        }
        assert_eq!(rounded(&r), Some(48.0));
    }

    #[test]
    fn auto_modes_resolve_as_wgpu_core_does() {
        use wgpu::PresentMode as P;
        assert_eq!(resolve(P::AutoVsync, &[P::Fifo, P::Immediate]), P::Fifo);
        assert_eq!(resolve(P::AutoVsync, &[P::Fifo, P::FifoRelaxed, P::Mailbox]), P::FifoRelaxed);
        assert_eq!(resolve(P::AutoNoVsync, &[P::Fifo, P::Mailbox]), P::Mailbox);
        assert_eq!(resolve(P::AutoNoVsync, &[P::Fifo]), P::Fifo);
        assert_eq!(resolve(P::Mailbox, &[P::Fifo, P::Mailbox]), P::Mailbox);
        for m in [P::Fifo, P::FifoRelaxed, P::Mailbox, P::Immediate, P::AutoVsync, P::AutoNoVsync] {
            assert_eq!(mode_from_code(mode_code(m)), Some(m));
        }
    }
}
