//! The events the loop hands the application.

use crate::dpi::{PhysicalPosition, PhysicalSize};
use crate::keyboard::{Key, Modifiers, PhysicalKey};

/// A key or button going down or up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementState {
    Pressed,
    Released,
}

/// A mouse button (SDL's 1 left, 2 middle, 3 right, 4 / 5 the side buttons).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    Other(u16),
}

/// A wheel turn: SDL's scroll amount in lines (fractional for a precise wheel or a trackpad), positive up / right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MouseScrollDelta {
    LineDelta(f32, f32),
    PixelDelta(PhysicalPosition<f64>),
}

/// A key press or release.
#[derive(Debug, Clone, PartialEq)]
pub struct KeyEvent {
    /// the key's position (SDL's scancode); `Unidentified` for text that came with no key press (an input method's commit)
    pub physical_key: PhysicalKey,
    /// what the press means: a named key, the text it typed, or nothing that types (a release has no text)
    pub logical_key: Key,
    /// the text typed by this press (SDL's text input event of the same press)
    pub text: Option<String>,
    pub state: ElementState,
    /// the keyboard's auto-repeat, not a new press
    pub repeat: bool,
    pub modifiers: Modifiers,
}

/// What happened to the window.
#[derive(Debug, Clone, PartialEq)]
pub enum WindowEvent {
    /// the close button, Alt+F4, Cmd+W
    CloseRequested,
    /// the window's size in pixels changed (a resize, a move to a display of another scale, full screen)
    Resized(PhysicalSize<u32>),
    /// the display scale changed (pixels per logical unit)
    ScaleFactorChanged { scale_factor: f64 },
    Focused(bool),
    /// the window is entirely off screen (covered, another Space, minimised) / back on screen
    Occluded(bool),
    /// the window went full screen (any way: Alt+Enter, the system's own control) / back to a window
    Fullscreen(bool),
    KeyboardInput { event: KeyEvent },
    MouseInput { state: ElementState, button: MouseButton },
    MouseWheel { delta: MouseScrollDelta },
    /// the pointer over the window, in pixels
    CursorMoved { position: PhysicalPosition<f64> },
    CursorEntered {},
    CursorLeft {},
    RedrawRequested,
    /// a finger on a touch screen (SDL's direct touch devices only: a trackpad's fingers are the mouse)
    Touch(Touch),
}

/// Where a finger is in its touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TouchPhase {
    Started,
    Moved,
    Ended,
    /// the system took the touch (a gesture of its own, an alert)
    Cancelled,
}

/// One finger's event: SDL's finger id (the same for the whole touch) and its place in the window's pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    pub id: u64,
    pub phase: TouchPhase,
    pub location: PhysicalPosition<f64>,
}

/// A device's own event, not tied to the pointer's place.
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum DeviceEvent {
    /// the mouse's relative motion (SDL's `xrel` / `yrel`, in window units)
    MouseMotion { delta: (f64, f64) },
}

/// The device a [`DeviceEvent`] came from (SDL's mouse id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DeviceId(pub u32);
