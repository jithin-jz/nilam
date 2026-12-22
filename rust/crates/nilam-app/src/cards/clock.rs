//! The time, the day and the date.

use nilam_core::layout::CardId;
use nilam_core::nls::Culture;
use nilam_core::time_text;
use windows::core::Result;

use super::{CAPTION, Card, Context, Event, LEFT, panel, size, text};
use crate::platform::canvas::{Canvas, Font, Weight};
use crate::platform::display;
use crate::theme::{SOFT_WHITE, Theme, WHITE};

const TIME: Font = text(42.0, Weight::Thin);
const DAY: Font = text(14.0, Weight::Light);

#[derive(Default, PartialEq)]
pub struct Clock {
    time: String,
    am_pm: String,
    day: String,
    date: String,
}

impl Card for Clock {
    fn handle(&mut self, event: &Event, cx: &mut Context) {
        if !matches!(event, Event::Shown | Event::Minute) {
            return;
        }
        let (now, culture) = (display::now(), Culture::User);
        let reading = time_text::format(now, cx.settings.clock, &culture);
        let fresh = Self {
            time: reading.time,
            am_pm: reading.am_pm,
            day: culture.date(now, "dddd"),
            date: time_text::date_line(now, &culture),
        };
        cx.repaint = *self != fresh;
        *self = fresh;
    }

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()> {
        panel(canvas, CardId::Clock, theme)?;

        // Text, font, colour, space to the left and above.
        let rows = [
            (&self.time, TIME, WHITE, 0.0, 0.0),
            (&self.am_pm, CAPTION, theme.caption, 2.0, -2.0),
            (&self.day, DAY, SOFT_WHITE, 2.0, 14.0),
            (&self.date, CAPTION, theme.caption, 2.0, 2.0),
        ];
        let lines = rows
            .into_iter()
            .map(|(text, font, color, left, above)| Ok((canvas.line(text, font)?, color, left, above)))
            .collect::<Result<Vec<_>>>()?;

        let height = size(CardId::Clock).1;
        let content: f32 = lines.iter().map(|(line, _, _, above)| line.height + above).sum();
        let mut y = (height - content) / 2.0;
        for (line, color, left, above) in &lines {
            y += above;
            canvas.draw(line, LEFT + left, y, *color)?;
            y += line.height;
        }
        Ok(())
    }

    fn description(&self) -> String {
        let time = format!("{} {}", self.time, self.am_pm);
        format!("{}, {}, {}", time.trim_end(), self.day, self.date)
    }
}
