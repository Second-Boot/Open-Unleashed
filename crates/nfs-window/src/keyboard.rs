//! Physical keys (SDL scancodes, the USB HID positions) and the logical key of a press.
//!
//! The port reads keys by **position** (the original's DirectInput scan codes, `nfs_input::scancode`, and the port's own
//! keys such as the physical `0` and `` ` ``, PORT-DEVIATION D63): a [`KeyCode`] names the key at a place on a US
//! keyboard whatever the layout prints on it, as an SDL scancode does. The variant names are the W3C `code` names
//! (the ones the bindings and the key tables were written against).

use sdl3_sys::scancode::*;

/// A key by its position on the keyboard (an SDL scancode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum KeyCode {
    Backquote,
    Backslash,
    BracketLeft,
    BracketRight,
    Comma,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Equal,
    IntlBackslash,
    IntlRo,
    IntlYen,
    KeyA,
    KeyB,
    KeyC,
    KeyD,
    KeyE,
    KeyF,
    KeyG,
    KeyH,
    KeyI,
    KeyJ,
    KeyK,
    KeyL,
    KeyM,
    KeyN,
    KeyO,
    KeyP,
    KeyQ,
    KeyR,
    KeyS,
    KeyT,
    KeyU,
    KeyV,
    KeyW,
    KeyX,
    KeyY,
    KeyZ,
    Minus,
    Period,
    Quote,
    Semicolon,
    Slash,
    AltLeft,
    AltRight,
    Backspace,
    CapsLock,
    ContextMenu,
    ControlLeft,
    ControlRight,
    Enter,
    SuperLeft,
    SuperRight,
    ShiftLeft,
    ShiftRight,
    Space,
    Tab,
    Convert,
    KanaMode,
    Lang1,
    Lang2,
    NonConvert,
    Delete,
    End,
    Help,
    /// SDL's SELECT (Android's DPAD_CENTER, the centre key of a TV remote's ring)
    Select,
    Home,
    Insert,
    PageDown,
    PageUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    NumLock,
    Numpad0,
    Numpad1,
    Numpad2,
    Numpad3,
    Numpad4,
    Numpad5,
    Numpad6,
    Numpad7,
    Numpad8,
    Numpad9,
    NumpadAdd,
    NumpadComma,
    NumpadDecimal,
    NumpadDivide,
    NumpadEnter,
    NumpadEqual,
    NumpadMultiply,
    NumpadSubtract,
    Escape,
    PrintScreen,
    ScrollLock,
    Pause,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    AudioVolumeDown,
    AudioVolumeMute,
    AudioVolumeUp,
}

/// SDL's scancode for each [`KeyCode`] (one row per key; the lookup in both directions walks it).
const TABLE: &[(SDL_Scancode, KeyCode)] = {
    use KeyCode::*;
    &[
        (SDL_SCANCODE_GRAVE, Backquote),
        (SDL_SCANCODE_BACKSLASH, Backslash),
        // the key beside Enter on an ISO keyboard (`#~`) is the same position's W3C `Backslash`
        (SDL_SCANCODE_NONUSHASH, Backslash),
        (SDL_SCANCODE_LEFTBRACKET, BracketLeft),
        (SDL_SCANCODE_RIGHTBRACKET, BracketRight),
        (SDL_SCANCODE_COMMA, Comma),
        (SDL_SCANCODE_0, Digit0),
        (SDL_SCANCODE_1, Digit1),
        (SDL_SCANCODE_2, Digit2),
        (SDL_SCANCODE_3, Digit3),
        (SDL_SCANCODE_4, Digit4),
        (SDL_SCANCODE_5, Digit5),
        (SDL_SCANCODE_6, Digit6),
        (SDL_SCANCODE_7, Digit7),
        (SDL_SCANCODE_8, Digit8),
        (SDL_SCANCODE_9, Digit9),
        (SDL_SCANCODE_EQUALS, Equal),
        (SDL_SCANCODE_NONUSBACKSLASH, IntlBackslash),
        (SDL_SCANCODE_INTERNATIONAL1, IntlRo),
        (SDL_SCANCODE_INTERNATIONAL3, IntlYen),
        (SDL_SCANCODE_A, KeyA),
        (SDL_SCANCODE_B, KeyB),
        (SDL_SCANCODE_C, KeyC),
        (SDL_SCANCODE_D, KeyD),
        (SDL_SCANCODE_E, KeyE),
        (SDL_SCANCODE_F, KeyF),
        (SDL_SCANCODE_G, KeyG),
        (SDL_SCANCODE_H, KeyH),
        (SDL_SCANCODE_I, KeyI),
        (SDL_SCANCODE_J, KeyJ),
        (SDL_SCANCODE_K, KeyK),
        (SDL_SCANCODE_L, KeyL),
        (SDL_SCANCODE_M, KeyM),
        (SDL_SCANCODE_N, KeyN),
        (SDL_SCANCODE_O, KeyO),
        (SDL_SCANCODE_P, KeyP),
        (SDL_SCANCODE_Q, KeyQ),
        (SDL_SCANCODE_R, KeyR),
        (SDL_SCANCODE_S, KeyS),
        (SDL_SCANCODE_T, KeyT),
        (SDL_SCANCODE_U, KeyU),
        (SDL_SCANCODE_V, KeyV),
        (SDL_SCANCODE_W, KeyW),
        (SDL_SCANCODE_X, KeyX),
        (SDL_SCANCODE_Y, KeyY),
        (SDL_SCANCODE_Z, KeyZ),
        (SDL_SCANCODE_MINUS, Minus),
        (SDL_SCANCODE_PERIOD, Period),
        (SDL_SCANCODE_APOSTROPHE, Quote),
        (SDL_SCANCODE_SEMICOLON, Semicolon),
        (SDL_SCANCODE_SLASH, Slash),
        (SDL_SCANCODE_LALT, AltLeft),
        (SDL_SCANCODE_RALT, AltRight),
        (SDL_SCANCODE_BACKSPACE, Backspace),
        (SDL_SCANCODE_CAPSLOCK, CapsLock),
        (SDL_SCANCODE_APPLICATION, ContextMenu),
        (SDL_SCANCODE_LCTRL, ControlLeft),
        (SDL_SCANCODE_RCTRL, ControlRight),
        (SDL_SCANCODE_RETURN, Enter),
        (SDL_SCANCODE_LGUI, SuperLeft),
        (SDL_SCANCODE_RGUI, SuperRight),
        (SDL_SCANCODE_LSHIFT, ShiftLeft),
        (SDL_SCANCODE_RSHIFT, ShiftRight),
        (SDL_SCANCODE_SPACE, Space),
        (SDL_SCANCODE_TAB, Tab),
        (SDL_SCANCODE_INTERNATIONAL4, Convert),
        (SDL_SCANCODE_INTERNATIONAL2, KanaMode),
        (SDL_SCANCODE_LANG1, Lang1),
        (SDL_SCANCODE_LANG2, Lang2),
        (SDL_SCANCODE_INTERNATIONAL5, NonConvert),
        (SDL_SCANCODE_DELETE, Delete),
        (SDL_SCANCODE_END, End),
        (SDL_SCANCODE_HELP, Help),
        (SDL_SCANCODE_HOME, Home),
        (SDL_SCANCODE_INSERT, Insert),
        (SDL_SCANCODE_PAGEDOWN, PageDown),
        (SDL_SCANCODE_PAGEUP, PageUp),
        (SDL_SCANCODE_DOWN, ArrowDown),
        (SDL_SCANCODE_LEFT, ArrowLeft),
        (SDL_SCANCODE_RIGHT, ArrowRight),
        (SDL_SCANCODE_UP, ArrowUp),
        (SDL_SCANCODE_NUMLOCKCLEAR, NumLock),
        (SDL_SCANCODE_KP_0, Numpad0),
        (SDL_SCANCODE_KP_1, Numpad1),
        (SDL_SCANCODE_KP_2, Numpad2),
        (SDL_SCANCODE_KP_3, Numpad3),
        (SDL_SCANCODE_KP_4, Numpad4),
        (SDL_SCANCODE_KP_5, Numpad5),
        (SDL_SCANCODE_KP_6, Numpad6),
        (SDL_SCANCODE_KP_7, Numpad7),
        (SDL_SCANCODE_KP_8, Numpad8),
        (SDL_SCANCODE_KP_9, Numpad9),
        (SDL_SCANCODE_KP_PLUS, NumpadAdd),
        (SDL_SCANCODE_KP_COMMA, NumpadComma),
        (SDL_SCANCODE_KP_PERIOD, NumpadDecimal),
        (SDL_SCANCODE_KP_DIVIDE, NumpadDivide),
        (SDL_SCANCODE_KP_ENTER, NumpadEnter),
        (SDL_SCANCODE_KP_EQUALS, NumpadEqual),
        (SDL_SCANCODE_KP_MULTIPLY, NumpadMultiply),
        (SDL_SCANCODE_KP_MINUS, NumpadSubtract),
        (SDL_SCANCODE_ESCAPE, Escape),
        (SDL_SCANCODE_SELECT, Select),
        (SDL_SCANCODE_PRINTSCREEN, PrintScreen),
        (SDL_SCANCODE_SCROLLLOCK, ScrollLock),
        (SDL_SCANCODE_PAUSE, Pause),
        (SDL_SCANCODE_F1, F1),
        (SDL_SCANCODE_F2, F2),
        (SDL_SCANCODE_F3, F3),
        (SDL_SCANCODE_F4, F4),
        (SDL_SCANCODE_F5, F5),
        (SDL_SCANCODE_F6, F6),
        (SDL_SCANCODE_F7, F7),
        (SDL_SCANCODE_F8, F8),
        (SDL_SCANCODE_F9, F9),
        (SDL_SCANCODE_F10, F10),
        (SDL_SCANCODE_F11, F11),
        (SDL_SCANCODE_F12, F12),
        (SDL_SCANCODE_F13, F13),
        (SDL_SCANCODE_F14, F14),
        (SDL_SCANCODE_F15, F15),
        (SDL_SCANCODE_F16, F16),
        (SDL_SCANCODE_F17, F17),
        (SDL_SCANCODE_F18, F18),
        (SDL_SCANCODE_F19, F19),
        (SDL_SCANCODE_F20, F20),
        (SDL_SCANCODE_F21, F21),
        (SDL_SCANCODE_F22, F22),
        (SDL_SCANCODE_F23, F23),
        (SDL_SCANCODE_F24, F24),
        (SDL_SCANCODE_VOLUMEDOWN, AudioVolumeDown),
        (SDL_SCANCODE_MUTE, AudioVolumeMute),
        (SDL_SCANCODE_VOLUMEUP, AudioVolumeUp),
    ]
};

impl KeyCode {
    /// The key at SDL scancode `sc`, `None` for a position this table does not name.
    pub fn from_scancode(sc: SDL_Scancode) -> Option<Self> {
        TABLE.iter().find(|(s, _)| *s == sc).map(|&(_, k)| k)
    }

    /// SDL's scancode of this key (the first table row: `Backslash` is SDL's `BACKSLASH`).
    pub fn scancode(self) -> SDL_Scancode {
        TABLE.iter().find(|(_, k)| *k == self).map_or(SDL_SCANCODE_UNKNOWN, |&(s, _)| s)
    }
}

/// The physical key of an event: a named position, or none (a text event that no key press came with).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PhysicalKey {
    Code(KeyCode),
    Unidentified,
}

/// The keys that have a meaning of their own rather than a character (the logical side of a press).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NamedKey {
    Enter,
    Escape,
    Backspace,
    Space,
    Tab,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
}

/// The logical key of a press: a named key, the text the press typed (SDL's text input for that press, so the layout,
/// Shift and dead keys are applied), or nothing that types.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key<S = String> {
    Named(NamedKey),
    Character(S),
    Unidentified,
}

impl Key<String> {
    /// The key with its text borrowed (to match on `Key::Character("b")`).
    pub fn as_ref(&self) -> Key<&str> {
        match self {
            Key::Named(n) => Key::Named(*n),
            Key::Character(s) => Key::Character(s.as_str()),
            Key::Unidentified => Key::Unidentified,
        }
    }
}

/// The named key a position stands for, whatever the layout (Enter, Escape, Backspace, Space, Tab, the arrows and the
/// editing block); the keypad's Enter is Enter.
pub fn named_key(code: KeyCode) -> Option<NamedKey> {
    Some(match code {
        KeyCode::Enter | KeyCode::NumpadEnter => NamedKey::Enter,
        KeyCode::Escape => NamedKey::Escape,
        KeyCode::Backspace => NamedKey::Backspace,
        KeyCode::Space => NamedKey::Space,
        KeyCode::Tab => NamedKey::Tab,
        KeyCode::ArrowUp => NamedKey::ArrowUp,
        KeyCode::ArrowDown => NamedKey::ArrowDown,
        KeyCode::ArrowLeft => NamedKey::ArrowLeft,
        KeyCode::ArrowRight => NamedKey::ArrowRight,
        KeyCode::Delete => NamedKey::Delete,
        KeyCode::Home => NamedKey::Home,
        KeyCode::End => NamedKey::End,
        KeyCode::PageUp => NamedKey::PageUp,
        KeyCode::PageDown => NamedKey::PageDown,
        _ => return None,
    })
}

/// The modifier keys held at a key event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Cmd on a Mac, the Windows key elsewhere
    pub gui: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_has_one_scancode_and_maps_back() {
        for &(sc, k) in TABLE {
            assert_eq!(KeyCode::from_scancode(sc), Some(k), "{sc:?}");
            // NONUSHASH shares Backslash: the way back gives the first row's scancode
            assert_eq!(KeyCode::from_scancode(k.scancode()), Some(k));
        }
    }

    #[test]
    fn the_keys_of_the_original_tables_are_physical_positions() {
        // the DirectInput rows of `nfs_input::scancode` and the port's own keys (D63's `0` and `` ` ``)
        assert_eq!(KeyCode::from_scancode(SDL_SCANCODE_0), Some(KeyCode::Digit0));
        assert_eq!(KeyCode::from_scancode(SDL_SCANCODE_GRAVE), Some(KeyCode::Backquote));
        assert_eq!(KeyCode::from_scancode(SDL_SCANCODE_KP_MINUS), Some(KeyCode::NumpadSubtract));
        assert_eq!(KeyCode::from_scancode(SDL_SCANCODE_RETURN), Some(KeyCode::Enter));
        assert_eq!(KeyCode::from_scancode(SDL_SCANCODE_UNKNOWN), None);
    }
}
