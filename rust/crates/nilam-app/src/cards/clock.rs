//! The time, the day and the date.

use nilam_core::layout::CardId;
use nilam_core::nls::{Culture, WallTime};
use nilam_core::settings::ClockChoice;
use nilam_core::time_text;
use windows::core::Result;

use super::{
    BODY, Card, Context, Event, FIGURE, FIGURE_TOP, FOOT_TOP, LEFT, drop_beside, label, panel, room,
};
use crate::platform::canvas::Canvas;
use crate::platform::display;
use crate::theme::{TEXT, Theme};

#[derive(Default, PartialEq)]
pub struct Clock {
    time: String,
    am_pm: String,
    day: String,
    date: String,
}

impl Clock {
    pub fn at(now: WallTime, choice: ClockChoice, culture: &Culture) -> Self {
        let reading = time_text::format(now, choice, culture);
        Self {
            time: reading.time,
            am_pm: reading.am_pm,
            day: culture.date(now, "dddd"),
            date: culture.date(now, "d MMMM yyyy"),
        }
    }
}

impl Card for Clock {
    fn handle(&mut self, event: &Event, cx: &mut Context) {
        if !matches!(event, Event::Shown | Event::Minute) {
            return;
        }
        let fresh = Self::at(display::now(), cx.settings.clock, &Culture::User);
        cx.repaint = *self != fresh;
        *self = fresh;
    }

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()> {
        const GAP: f32 = 4.0;
        panel(canvas, CardId::Clock, theme)?;
        label(canvas, CardId::Clock, &self.day, theme)?;

        let room = room(CardId::Clock);
        let time = canvas.line(&self.time, FIGURE)?;
        canvas.draw(&time, LEFT, FIGURE_TOP, TEXT)?;
        let beside = time.width + GAP;
        let am_pm = canvas.line_within(&self.am_pm, BODY, room - beside)?;
        let top = FIGURE_TOP + drop_beside(FIGURE, BODY);
        canvas.draw(&am_pm, LEFT + beside, top, theme.caption)?;

        let date = canvas.line_within(&self.date, BODY, room)?;
        canvas.draw(&date, LEFT, FOOT_TOP, theme.caption)
    }

    fn description(&self) -> String {
        let time = format!("{} {}", self.time, self.am_pm);
        format!("{}, {}, {}", time.trim_end(), self.day, self.date)
    }
}
