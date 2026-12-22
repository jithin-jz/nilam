//! How full the battery is, and whether it is filling.

use nilam_core::layout::CardId;
use nilam_core::stats;
use windows::core::Result;

use super::{AQUA, CAPTION, Card, Context, Event, LEFT, Rows, TOP, bar, panel, text};
use crate::platform::canvas::{Canvas, Font, Weight};
use crate::theme::{BRIGHT_WHITE, Theme, WHITE};

const PERCENT: Font = text(40.0, Weight::Thin);
const STATUS: Font = text(12.0, Weight::Regular);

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
        let mut rows = Rows {
            canvas,
            left: LEFT,
            y: TOP,
        };
        rows.add(&canvas.line("BATTERY", CAPTION)?, theme.caption, 0.0, 0.0)?;
        rows.add(&canvas.line(&self.percent_text(), PERCENT)?, WHITE, 0.0, 10.0)?;
        rows.add(&canvas.line(self.status(), STATUS)?, BRIGHT_WHITE, 1.0, 2.0)?;
        let percent = self.percent().map_or(0, i32::from);
        bar(canvas, CardId::Battery, rows.y + 14.0, 5.0, 3.0, percent, AQUA)
    }

    fn description(&self) -> String {
        format!("Battery: {}, {}", self.percent_text(), self.status())
    }
}
