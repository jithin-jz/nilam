//! Processor, memory and free disk space.

use nilam_core::layout::CardId;
use nilam_core::stats;
use windows::core::Result;

use super::{CAPTION, Card, Context, Event, LAVENDER, LEFT, Rows, SKY, TOP, bar, panel, size, text};
use crate::platform::canvas::{Canvas, Color, Font, Weight};
use crate::platform::machine::Reading;
use crate::theme::{DIM_WHITE, NEAR_WHITE, Theme};

const LABEL: Font = text(11.0, Weight::Regular);
const VALUE: Font = text(15.0, Weight::Regular);

#[derive(Default, PartialEq)]
pub struct System {
    cpu: Option<i32>,
    ram: Option<i32>,
    disk: String,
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
            disk: disk_free.map(stats::disk_text).unwrap_or_default(),
        };
        cx.repaint = *self != fresh;
        *self = fresh;
    }

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()> {
        const BAR_HEIGHT: f32 = 4.0;
        const GAP: f32 = 12.0;
        panel(canvas, CardId::System, theme)?;
        let right = size(CardId::System).0 - LEFT;
        let mut rows = Rows {
            canvas,
            left: LEFT,
            y: TOP,
        };
        rows.add(&canvas.line("SYSTEM", CAPTION)?, theme.caption, 0.0, 0.0)?;
        let mut meter = |label: &str, percent: Option<i32>, color: Color| {
            rows.y += GAP;
            let value = canvas.line(&percent_text(percent), VALUE)?;
            canvas.draw(&canvas.line(label, LABEL)?, LEFT, rows.y, DIM_WHITE)?;
            canvas.draw(&value, right - value.width, rows.y, NEAR_WHITE)?;
            rows.y += value.height + 5.0;
            bar(
                canvas,
                CardId::System,
                rows.y,
                BAR_HEIGHT,
                2.0,
                percent.unwrap_or(0),
                color,
            )?;
            rows.y += BAR_HEIGHT;
            Ok::<_, windows::core::Error>(())
        };
        meter("CPU", self.cpu, SKY)?;
        meter("RAM", self.ram, LAVENDER)?;
        rows.add(&canvas.line(&self.disk, CAPTION)?, theme.caption, 0.0, GAP)
    }

    fn description(&self) -> String {
        let (cpu, ram) = (percent_text(self.cpu), percent_text(self.ram));
        format!("System: CPU {cpu}, RAM {ram}, {}", self.disk)
    }
}

pub(super) fn percent_text(percent: Option<i32>) -> String {
    percent.map_or_else(|| "--".to_owned(), |percent| format!("{percent}%"))
}
