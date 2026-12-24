//! How full the battery is, and whether it is filling.

use nilam_core::layout::CardId;
use nilam_core::stats;
use windows::core::Result;

use super::{
    BAR_HEIGHT, BODY, BODY_TOP, Card, Context, Event, FIGURE, FIGURE_TOP, FOOT_BASE, LEFT, bar, label, panel,
    room,
};
use crate::platform::canvas::Canvas;
use crate::theme::{TEXT, Theme};

#[derive(Default)]
pub struct Battery {
    /// `None` before the first reading.
    now: Option<stats::Battery>,
}

impl Battery {
    fn percent(&self) -> Option<u8> {
        self.now.and_then(|battery| battery.percent)
    }

    fn percent_text(&self) -> String {
        match self.now {
            None => "--".to_owned(),
            Some(stats::Battery { percent: None, .. }) => "n/a".to_owned(),
            Some(stats::Battery {
                percent: Some(percent),
                ..
            }) => format!("{percent}%"),
        }
    }

    fn status(&self) -> &'static str {
        match &self.now {
            Some(battery) if battery.percent.is_some() => battery.status(),
            _ => "--",
        }
    }
}

impl Card for Battery {
    fn handle(&mut self, event: &Event, cx: &mut Context) {
        if let Event::Stats(reading) = event {
            cx.repaint = self.now != Some(reading.battery);
            self.now = Some(reading.battery);
        }
    }

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()> {
        panel(canvas, CardId::Battery, theme)?;
        label(canvas, CardId::Battery, "Battery", theme)?;
        canvas.draw(
            &canvas.line(&self.percent_text(), FIGURE)?,
            LEFT,
            FIGURE_TOP,
            TEXT,
        )?;
        canvas.draw(&canvas.line(self.status(), BODY)?, LEFT, BODY_TOP, TEXT)?;
        let percent = self.percent().map_or(0, i32::from);
        bar(
            canvas,
            (LEFT, FOOT_BASE - BAR_HEIGHT),
            room(CardId::Battery),
            percent,
        )
    }

    fn description(&self) -> String {
        format!("Battery: {}, {}", self.percent_text(), self.status())
    }
}
