//! The right-click menu of a text box.

use crate::log;
use crate::platform::edit::{Action, EditBox};
use crate::platform::window::{ItemState, MenuItem, Window};

/// `host` is any window to show the menu from, and `window` the one the text is in.
pub fn show(host: &Window, window: &Window, editor: &EditBox) {
    let entries = [
        (1, "Cut", Action::Cut),
        (2, "Copy", Action::Copy),
        (3, "Paste", Action::Paste),
    ];
    let items = entries.map(|(id, text, action)| {
        let state = if editor.can(action) {
            ItemState::Plain
        } else {
            ItemState::Disabled
        };
        MenuItem::Command { id, text, state }
    });
    match host.popup_menu(window, &items) {
        Ok(picked) => {
            if let Some((_, _, action)) = entries.iter().find(|(id, _, _)| Some(*id) == picked) {
                editor.act(*action);
            }
        }
        Err(error) => log::error("menu", &error),
    }
}
