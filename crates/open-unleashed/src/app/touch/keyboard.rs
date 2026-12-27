//! The phone's keyboard: up while a text field has the focus.

use super::*;
use nfs_window::event::KeyEvent;
use nfs_window::keyboard::{Key, NamedKey};

impl App {
    /// A text field has the focus, and its keyboard was not put away.
    pub(super) fn touch_text_wanted(&mut self) -> bool {
        if self.touch_modal_text() {
            return !self.touch.kb_modal_away;
        }
        self.touch.kb_modal_away = false;
        let Some(l) = self.fe.layout_preview.as_ref() else { return false };
        let Some(i) = l.focused_input() else {
            self.touch.kb_away = None;
            return false;
        };
        if self.touch.kb_away == Some(i) && l.input_clicked(i) {
            self.touch.kb_away = None;
        }
        self.touch.kb_away != Some(i)
    }

    /// A dialog with a text field is up: it has no widget of the screen's to tap, so a tap anywhere switches its keyboard.
    pub(crate) fn touch_modal_text(&self) -> bool {
        self.replay_save.up && !self.replay_save.overwrite || self.fe.dialog.as_ref().is_some_and(|(d, _)| d.up && d.field.is_some())
    }

    /// The screen's text field keeps what was typed and lets the keyboard go.
    pub(super) fn touch_keyboard_away(&mut self) {
        if let Some(l) = self.fe.layout_preview.as_mut()
            && let Some(i) = l.focused_input()
        {
            l.blur_input(i);
            self.touch.kb_away = Some(i);
        }
    }

    /// The on-screen keyboard's Return: it is handled as Return first (the field commits, a dialog takes it: `window_event`), then this.
    pub(crate) fn touch_keyboard_return(&self, k: &KeyEvent) -> bool {
        self.touch.keyboard && !self.touch.in_return && k.state == ElementState::Pressed && matches!(k.logical_key, Key::Named(NamedKey::Enter))
    }

    /// After the on-screen keyboard's Return (`modal`: a dialog's field had it): the keyboard goes, whatever Return did (an untouched
    /// box has no text to commit), and the field keeps the focus.
    pub(crate) fn touch_return(&mut self, modal: bool) {
        if modal {
            self.touch.kb_modal_away = true;
        } else {
            self.touch_keyboard_away();
        }
    }
}
