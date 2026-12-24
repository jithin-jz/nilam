//! Processor, memory and free disk space.

use nilam_core::layout::CardId;
use nilam_core::stats;
use windows::core::Result;

use super::{
    ASCENT, BAR_HEIGHT, BODY, BODY_TOP, Card, Context, Event, FOOT_TOP, LEFT, bar, label, panel, room,
};
use crate::platform::canvas::Canvas;
use crate::platform::machine::Reading;
use crate::theme::{TEXT, Theme};

#[derive(Default, PartialEq)]
pub struct System {
    cpu: Option<i32>,
    ram: Option<i32>,
    /// Free, in GB.
    disk: Option<i32>,
}

impl System {
    fn disk_text(&self) -> String {
        self.disk
            .map_or_else(|| "--".to_owned(), |free| format!("{free} GB free"))
    }
}

impl Card for System {
    fn handle(&mut self, event: &Event, cx: &mut Context) {
        let Event::Stats(Reading {
            cpu_percent,
            ram_percent,
            disk_free,
            ..
        }) = event
        else {
            return;
        };
        let fresh = Self {
            // A reading that failed leaves the last one standing.
            cpu: cpu_percent.or(self.cpu),
            ram: ram_percent.or(self.ram),
            disk: disk_free.map(stats::gigabytes),
        };
        cx.repaint = *self != fresh;
        *self = fresh;
    }

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()> {
        /// The last two rows are where the other cards have their last two lines.
        const ROW: f32 = FOOT_TOP - BODY_TOP;
        /// From the top of a row to its bar, which is at half the height of the digits.
        const BAR: f32 = BODY.size * (ASCENT - 0.35) - BAR_HEIGHT / 2.0;
        const GAP: f32 = 8.0;
        panel(canvas, CardId::System, theme)?;
        label(canvas, CardId::System, "System", theme)?;
        let right = LEFT + room(CardId::System);
        let row = |top: f32, name: &str, value: &str| {
            let value = canvas.line(value, BODY)?;
            canvas.draw(&canvas.line(name, BODY)?, LEFT, top, theme.caption)?;
            canvas.draw(&value, right - value.width, top, TEXT)
        };
        // Between the longest name and the longest number, so that both bars start
        // at the same place and stay there.
        let start = LEFT + canvas.line("Memory", BODY)?.width + GAP;
        let whole = right - canvas.line("100%", BODY)?.width - GAP - start;
        for (top, name, percent) in [
            (FOOT_TOP - 2.0 * ROW, "CPU", self.cpu),
            (FOOT_TOP - ROW, "Memory", self.ram),
        ] {
            row(top, name, &percent_text(percent))?;
            bar(canvas, (start, top + BAR), whole, percent.unwrap_or(0))?;
        }
        row(FOOT_TOP, "Disk", &self.disk_text())
    }

    fn description(&self) -> String {
        let (cpu, ram) = (percent_text(self.cpu), percent_text(self.ram));
        format!("System: CPU {cpu}, memory {ram}, disk {}", self.disk_text())
    }
}

pub(super) fn percent_text(percent: Option<i32>) -> String {
    percent.map_or_else(|| "--".to_owned(), |percent| format!("{percent}%"))
}
