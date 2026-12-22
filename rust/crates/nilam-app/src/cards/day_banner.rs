//! The weekday, in large spaced capitals across the top of the screen.

use nilam_core::banner_text::{self, Pieces};
use nilam_core::layout::{self, CardId};
use nilam_core::nls::Culture;
use windows::core::Result;

use super::{Card, Context, Event, size};
use crate::platform::canvas::{Canvas, Family, Font, Line, Weight};
use crate::platform::display;
use crate::platform::shadow::Shadow;
use crate::theme::{BANNER_WHITE, Theme};

const FONT_SIZE: f32 = 54.0;

/// The size is right for THURSDAY; WEDNESDAY runs wider and may outgrow the
/// room between the cards. Shrinking it beats reserving more for one word a week.
const MIN_SCALE: f32 = 0.75;

/// A face, and the spacing tuned for it.
struct Face {
    family: Family,
    /// Space between letters, as a part of the font size.
    tracking: f32,
    /// So that different faces fill about the same line.
    scale: f32,
}

/// Anurati, which the banner was designed around, is free for personal use only
/// and so not part of the app, but preferred if the user put a copy in `fonts`.
const ANURATI: Face = Face {
    family: Family::Bundled("Anurati"),
    tracking: 0.4714,
    scale: 1.0,
};
const MICHROMA: Face = Face {
    family: Family::Bundled("Michroma"),
    tracking: 0.30,
    scale: 0.85,
};
const PLAIN: Face = Face {
    family: Family::Text,
    tracking: 0.30,
    scale: 1.0,
};

pub struct DayBanner {
    day: String,
    /// How wide the word may be before it has to shrink.
    room: f64,
}

impl Default for DayBanner {
    fn default() -> Self {
        Self {
            day: String::new(),
            room: layout::BANNER_WIDTH,
        }
    }
}

impl DayBanner {
    /// The letters, each with the space it takes up, and their full width.
    fn letters(&self, canvas: &Canvas, scale: f32) -> Result<(Vec<(Line, f32)>, f32)> {
        let has = |face: &Face, letter| matches!(face.family, Family::Bundled(name) if canvas.bundled_has(name, letter));
        let face = [ANURATI, MICHROMA]
            .into_iter()
            .find(|face| has(face, 'A'))
            .unwrap_or(PLAIN);
        let size = FONT_SIZE * face.scale * scale;
        let line = |text: &str, letter: char| {
            // A letter the face does not have comes from the next one that does.
            let family = [&face, &MICHROMA].into_iter().find(|face| has(face, letter));
            let family = family.map_or(Family::Text, |face| face.family);
            canvas.line(
                text,
                Font {
                    family,
                    size,
                    weight: Weight::Regular,
                },
            )
        };
        let mut lines = match banner_text::pieces(&self.day) {
            Pieces::Tracked(letters) => letters
                .into_iter()
                .map(|letter| {
                    let line = line(letter.encode_utf8(&mut [0; 4]), letter)?;
                    let step = line.width + face.tracking * size;
                    Ok((line, step))
                })
                .collect::<Result<Vec<_>>>()?,
            Pieces::Whole(word) => {
                let line = line(&word, word.chars().next().unwrap_or(' '))?;
                let step = line.width;
                vec![(line, step)]
            }
        };
        // No space after the last one, or the word would sit off centre.
        if let Some((line, step)) = lines.last_mut() {
            *step = line.width;
        }
        let width = lines.iter().map(|(_, step)| step).sum();
        Ok((lines, width))
    }
}

impl Card for DayBanner {
    fn handle(&mut self, event: &Event, cx: &mut Context) {
        match event {
            Event::Shown | Event::Minute => {
                let day = banner_text::day_name(display::now(), &Culture::User);
                cx.repaint = self.day != day;
                self.day = day;
            }
            #[expect(clippy::float_cmp, reason = "the same plan gives the same number")]
            Event::Room(room) => {
                cx.repaint = self.room != *room;
                self.room = *room;
            }
            _ => {}
        }
    }

    fn paint(&self, canvas: &Canvas, _: &Theme) -> Result<()> {
        #[expect(clippy::cast_possible_truncation, reason = "a few hundred pixels")]
        let room = self.room as f32;
        let (mut letters, mut width) = self.letters(canvas, 1.0)?;
        if width > room {
            (letters, width) = self.letters(canvas, (room / width).max(MIN_SCALE))?;
        }
        let (banner_width, banner_height) = size(CardId::DayBanner);
        let height = letters.iter().map(|(line, _)| line.height).fold(0.0, f32::max);
        let (mut x, y) = ((banner_width - width) / 2.0, (banner_height - height) / 2.0);
        for (line, step) in &letters {
            canvas.draw(line, x, y, BANNER_WHITE)?;
            x += step;
        }
        Ok(())
    }

    fn description(&self) -> String {
        self.day.clone()
    }

    /// Keeps the thin strokes legible over a light wallpaper.
    fn shadow(&self) -> Option<Shadow> {
        Some(Shadow {
            radius: 18.0,
            opacity: 0.55,
        })
    }
}

#[cfg(test)]
impl DayBanner {
    pub fn sample(day: &str, room: f64) -> Self {
        Self {
            day: day.to_owned(),
            room,
        }
    }
}
