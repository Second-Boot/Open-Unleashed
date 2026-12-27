//! The app's life on a phone: its start, the background and back.

use super::*;

/// What iOS asks of a game at its start. The screen stays on while the game is in front (a replay, a movie and a race have long
/// stretches without a touch; SDL's screen saver switch is UIKit's idle timer, and iOS restores it when the game leaves), and the sound
/// does not follow the ring / silent switch: `cpal` leaves the session at its default category, which that switch silences.
#[cfg(target_os = "ios")]
pub(crate) fn ios_setup() {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    #[link(name = "AVFAudio", kind = "framework")]
    unsafe extern "C" {
        static AVAudioSessionCategoryPlayback: *mut AnyObject;
    }
    // SAFETY: called on the main thread (window creation, SDL's video is up); the session's `setCategory:error:` takes the
    // framework's constant and a null error pointer
    unsafe {
        nfs_window::sdl3_sys::video::SDL_DisableScreenSaver();
        let session: *mut AnyObject = msg_send![class!(AVAudioSession), sharedInstance];
        let error: *mut *mut AnyObject = std::ptr::null_mut();
        let ok: bool = msg_send![session, setCategory: AVAudioSessionCategoryPlayback, error: error];
        tracing::info!(ok, "audio session: playback");
    }
}

impl App {
    /// The app leaves the screen. iOS stops a background app's GPU work and may end it at any time, so frames stop here, a race
    /// pauses, and an end from now on is a normal one, not a crash for the start-up guard.
    pub(crate) fn touch_suspended(&mut self) {
        self.touch.fingers.clear();
        // a finger held down as the mouse may never report its end: let go at the next frame
        if self.touch.pointer.take().is_some() {
            self.touch.release_due = Some(self.touch.frame);
        }
        self.touch_pad_changed();
        if self.touch_driving() && self.net.session.is_none() {
            self.touch.pause_due = PauseDue::Press;
        }
        crate::guard::end();
        // Android: the game's thread stops right after this (SDL blocks its pump until the resume), and the process may be ended
        // in the background: the sound stops and the pipelines built so far are kept
        #[cfg(target_os = "android")]
        {
            if let Some(a) = &self.snd.audio {
                a.set_device_paused(true);
            }
            nfs_renderer::shader_cache_save();
        }
    }

    /// The app comes back: the frames go on.
    pub(crate) fn touch_resumed(&mut self) {
        if !enabled() {
            return;
        }
        // Android destroyed the window's native surface in the background (iOS keeps its layer): the renderer drawing now (the
        // start-up movies have it while they play) makes a new one of SDL's new `ANativeWindow`
        #[cfg(target_os = "android")]
        {
            if let Some(r) = self.intro.as_mut().map(|i| &mut i.renderer).or(self.renderer.as_mut()) {
                r.recreate_surface();
            }
            if let Some(a) = &self.snd.audio {
                a.set_device_paused(false);
            }
        }
        if let Some(w) = &self.window {
            w.request_redraw();
        }
        if let Some(i) = &self.intro {
            i.window.request_redraw();
        }
    }
}
