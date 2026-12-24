//! A few lines of the user's own, saved as they are typed.

use std::path::PathBuf;
use std::rc::Rc;

use nilam_core::atomic_file::{read_all_text, write_all_text};
use nilam_core::layout::CardId;
use windows::core::Result;

use super::{At, BODY, Card, Context, Event, LEFT, label, panel, room};
use crate::log;
use crate::platform::canvas::{Area, Canvas};
use crate::platform::edit::{EditBox, Lines, Style};
use crate::platform::window::{Cursor, Window};
use crate::theme::{HINT, Theme, WHITE};

const BOX_TOP: f32 = 40.0;
const BOX_HEIGHT: f32 = 96.0;
/// A grey stands in for the original's 95% white, and a deep blue for its 30%
/// highlight.
const STYLE: Style = Style {
    size: BODY.size,
    lines: Lines::Many,
    text: 0x00f5_f5f5,
    selection: 0x004f_310d,
    caret: WHITE,
};

const SAVE: usize = 1;
/// Long enough that a burst of typing is one write, short enough that a crash
/// right after a pause loses nothing a person would notice.
const SAVE_DELAY_MS: u32 = 600;

const UNREADABLE: &str = "Your notes could not be opened just now. They are untouched on disk - \
                          restart the widgets to try again.";

pub struct Notes {
    editor: Rc<EditBox>,
    /// Known without going through the text each time the caret blinks.
    is_blank: bool,
    file: PathBuf,
    unsaved: bool,
}

impl Notes {
    pub fn new(window: &Window, scale: f32, file: PathBuf) -> Result<Self> {
        let area = Area::new(LEFT, BOX_TOP, room(CardId::Notes), BOX_HEIGHT);
        let editor = EditBox::new(window, area, STYLE, scale)?;
        match read_all_text(&file) {
            Ok(text) => editor.set_text(&text.unwrap_or_default())?,
            Err(error) => {
                // The file is there but cannot be read. Saving would replace it
                // with whatever is typed into an empty box, so nothing can be
                // typed until a later start reads it.
                log::error("notes", &error);
                editor.set_text(UNREADABLE)?;
                editor.set_read_only();
            }
        }
        Ok(Self {
            is_blank: editor.is_empty(),
            editor: Rc::new(editor),
            file,
            unsaved: false,
        })
    }

    fn save(&mut self, cx: &mut Context) {
        cx.window.stop_timer(SAVE);
        if !std::mem::take(&mut self.unsaved) {
            return;
        }
        let saved = match self.editor.text() {
            Ok(text) => write_all_text(&self.file, &text).map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        if let Err(error) = saved {
            log::warn("notes", &format!("not saved: {error}"));
            // Tried again with the next change, or when the box loses the keyboard.
            self.unsaved = true;
        }
    }
}

impl Card for Notes {
    fn handle(&mut self, event: &Event, cx: &mut Context) {
        match event {
            Event::Edited => {
                self.unsaved = true;
                self.is_blank = self.editor.is_empty();
                // Starts over with every key.
                cx.window.start_timer(SAVE, SAVE_DELAY_MS);
            }
            Event::Timer(SAVE) | Event::Flush => self.save(cx),
            _ => {}
        }
    }

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()> {
        panel(canvas, CardId::Notes, theme)?;
        label(canvas, CardId::Notes, "Notes", theme)?;
        if self.is_blank {
            let color = if theme.high_contrast { theme.caption } else { HINT };
            canvas.draw(&canvas.line("Type a note", BODY)?, LEFT, BOX_TOP, color)?;
        }
        self.editor.draw(canvas)
    }

    fn description(&self) -> String {
        "Notes".to_owned()
    }

    fn cursor(&self, at: At) -> Cursor {
        if self.editor.is_text(at) {
            Cursor::Text
        } else {
            Cursor::Arrow
        }
    }

    fn editor(&self) -> Option<Rc<EditBox>> {
        Some(self.editor.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::windows::fs::OpenOptionsExt as _;

    use nilam_core::settings::Settings;

    use super::*;
    use crate::platform::window::Input;

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nilam-{name}-{}.txt", std::process::id()))
    }

    fn typed(card: &mut Notes, window: &Window, text: &str) {
        for unit in text.encode_utf16() {
            for input in Input::typed(window, unit) {
                card.editor.input(&input);
            }
        }
        let mut cx = Context::new(&SETTINGS, window);
        if card.editor.take_changed() {
            card.handle(&Event::Edited, &mut cx);
        }
        card.handle(&Event::Flush, &mut cx);
    }

    static SETTINGS: std::sync::LazyLock<Settings> = std::sync::LazyLock::new(Settings::default);

    #[test]
    fn what_is_typed_is_on_disk_with_windows_line_ends() {
        let file = file("notes");
        fs::write(&file, "milk\r\n\r\nമലയാളം 😀\n<b>\t{\\rtf1}").unwrap();
        let window = Window::card("notes test", true).unwrap();
        let mut card = Notes::new(&window, 1.5, file.clone()).unwrap();
        assert!(!card.editor.take_changed(), "loading is not a change");

        // The caret starts at the top.
        typed(&mut card, &window, "2 l\rof ");
        let expected = "2 l\r\nof milk\r\n\r\nമലയാളം 😀\r\n<b>\t{\\rtf1}";
        assert_eq!(fs::read_to_string(&file).unwrap(), expected);

        // Nothing new, nothing written.
        fs::write(&file, "from elsewhere").unwrap();
        typed(&mut card, &window, "");
        assert_eq!(fs::read_to_string(&file).unwrap(), "from elsewhere");
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn more_than_a_screenful_survives() {
        let file = file("long-notes");
        let long = "0123456789 abcdefghij\r\n".repeat(5000);
        fs::write(&file, &long).unwrap();
        let window = Window::card("notes test", true).unwrap();
        let mut card = Notes::new(&window, 1.0, file.clone()).unwrap();
        typed(&mut card, &window, "x");
        assert_eq!(fs::read_to_string(&file).unwrap(), format!("x{long}"));
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_written() {
        let file = file("locked-notes");
        fs::write(&file, "precious").unwrap();
        let window = Window::card("notes test", true).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap();
        let mut card = Notes::new(&window, 1.0, file.clone()).unwrap();
        drop(lock);
        assert_eq!(card.editor.text().unwrap(), UNREADABLE);
        typed(&mut card, &window, "oops");
        assert_eq!(card.editor.text().unwrap(), UNREADABLE);
        assert_eq!(fs::read_to_string(&file).unwrap(), "precious");
        fs::remove_file(file).unwrap();
    }
}
