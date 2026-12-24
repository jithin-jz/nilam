//! The cards: what each one shows, and what it does when something happens.

mod battery;
mod clock;
mod day_banner;
mod media;
mod notes;
mod photos;
#[cfg(test)]
mod samples;
mod sky;
mod system;
mod weather;

use std::rc::Rc;

use nilam_core::layout::CardId;
use nilam_core::settings::Settings;
use nilam_core::store::StateDir;
use windows::core::Result;

use crate::platform::canvas::{Area, Canvas, Family, Font, Weight};
use crate::platform::edit::EditBox;
use crate::platform::machine::Reading;
use crate::platform::shadow::Shadow;
use crate::platform::window::{Cursor, MenuItem, Pointer, Window};
use crate::theme::{TEXT, Theme};

/// A place on a card, in device-independent pixels from its top left corner.
pub type At = (f32, f32);

pub trait Card {
    /// Something happened that the card may care about.
    fn handle(&mut self, event: &Event, cx: &mut Context);

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()>;

    /// The card's content in words, for a screen reader.
    fn description(&self) -> String;

    /// Entries for the right-click menu, above the ones every card has.
    fn menu(&self) -> Vec<MenuItem> {
        Vec::new()
    }

    fn cursor(&self, _: At) -> Cursor {
        Cursor::Arrow
    }

    /// The box that typing goes to, if the card has one.
    fn editor(&self) -> Option<Rc<EditBox>> {
        None
    }

    fn shadow(&self) -> Option<Shadow> {
        None
    }
}

pub enum Event<'a> {
    /// The window is on screen: time for the first fetch.
    Shown,
    /// Another minute, or the clock or its format was changed.
    Minute,
    Stats(&'a Reading),
    /// The computer woke up, or got on a network.
    Wake,
    /// One of the timers the card started on its own window.
    Timer(usize),
    /// A background job has something ready.
    Delivery,
    Pointer(Pointer<At>),
    /// A press that did not turn into a drag.
    Click,
    /// One of the card's own menu entries.
    Command(u32),
    /// The user changed the text in the box.
    Edited,
    /// How wide the banner's text may be.
    Room(f64),
    /// Write what is not on disk yet.
    Flush,
}

/// What a card has at hand while it handles an event, and what it wants done after.
pub struct Context<'a> {
    pub settings: &'a Settings,
    pub window: &'a Window,
    pub repaint: bool,
    /// Only this changed, and none of the words. For what moves many times a second.
    pub repaint_part: Option<Area>,
    /// The press was for something on the card: do not drag the card.
    pub handled: bool,
    pub open: Option<Open>,
}

impl<'a> Context<'a> {
    pub fn new(settings: &'a Settings, window: &'a Window) -> Self {
        Self {
            settings,
            window,
            repaint: false,
            repaint_part: None,
            handled: false,
            open: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    Settings,
    Url(&'static str),
}

pub fn takes_focus(card: CardId) -> bool {
    card == CardId::Notes
}

pub fn create(
    card: CardId,
    settings: &Settings,
    window: &Window,
    scale: f64,
    state: &StateDir,
) -> Result<Box<dyn Card>> {
    #[expect(clippy::cast_possible_truncation, reason = "a display scale, 1 to 5")]
    let scale = scale as f32;
    Ok(match card {
        CardId::DayBanner => Box::new(day_banner::DayBanner::default()),
        CardId::Clock => Box::new(clock::Clock::default()),
        CardId::Weather => Box::new(weather::Weather::new(window)),
        CardId::Media => Box::new(media::Media::new(settings, window, scale)),
        CardId::System => Box::new(system::System::default()),
        CardId::Battery => Box::new(battery::Battery::default()),
        CardId::Notes => Box::new(notes::Notes::new(window, scale, state.file("notes.txt"))?),
    })
}

/// What a card is about, in its top left corner.
const LABEL: Font = text(12.0, Weight::SemiBold);
const BODY: Font = text(12.0, Weight::Regular);
/// The one thing a small card is looked at for.
const FIGURE: Font = text(40.0, Weight::Thin);

const BORDER: f32 = 1.0;
/// The same as the search box has.
const CORNER: f32 = 16.0;

// Every card keeps to these, so that what stands side by side on the desktop is
// on one line: a label, a figure, a line about it, and one more at the bottom.
const LEFT: f32 = 18.0;
const TOP: f32 = 16.0;
const FIGURE_TOP: f32 = 38.0;
const BODY_TOP: f32 = 94.0;
const FOOT_TOP: f32 = 128.0;
/// What the letters of the bottom line stand on.
const FOOT_BASE: f32 = FOOT_TOP + BODY.size * ASCENT;

/// From the top of a line in Segoe UI to what its letters stand on, for a size of 1.
const ASCENT: f32 = 1.079;

const fn text(size: f32, weight: Weight) -> Font {
    Font {
        family: Family::Text,
        size,
        weight,
    }
}

const fn icon(size: f32) -> Font {
    Font {
        family: Family::Icons,
        size,
        weight: Weight::Regular,
    }
}

/// The card's size.
#[expect(clippy::cast_possible_truncation, reason = "a few hundred pixels")]
fn size(card: CardId) -> (f32, f32) {
    let (width, height) = card.size();
    (width as f32, height as f32)
}

/// The translucent panel every card but the banner sits on.
fn panel(canvas: &Canvas, card: CardId, theme: &Theme) -> Result<()> {
    let (width, height) = size(card);
    let whole = Area::new(0.0, 0.0, width, height);
    let half = BORDER / 2.0;
    canvas.fill_rounded(whole.inset(BORDER), CORNER - half, theme.background)?;
    canvas.stroke_rounded(whole.inset(half), CORNER, BORDER, theme.border)
}

/// The width a card has for its content.
fn room(card: CardId) -> f32 {
    size(card).0 - 2.0 * LEFT
}

/// The card's first line.
fn label(canvas: &Canvas, card: CardId, text: &str, theme: &Theme) -> Result<()> {
    canvas.draw(
        &canvas.line_within(text, LABEL, room(card))?,
        LEFT,
        TOP,
        theme.caption,
    )
}

/// How much lower a line has to start than one in the larger `other`, for the
/// letters of both to stand on the same line.
fn drop_beside(other: Font, font: Font) -> f32 {
    (other.size - font.size) * ASCENT
}

const BAR_HEIGHT: f32 = 2.0;

/// A line that starts at `left` and is `whole` long at 100 percent. The number is
/// always near it, so nothing has to show how long it could be.
fn bar(canvas: &Canvas, (left, top): At, whole: f32, percent: i32) -> Result<()> {
    if percent <= 0 {
        return Ok(());
    }
    #[expect(clippy::cast_precision_loss, reason = "1 to 100")]
    let width = whole * percent.min(100) as f32 / 100.0;
    // Anything narrower would not be round.
    let line = Area::new(left, top, width.max(BAR_HEIGHT), BAR_HEIGHT);
    canvas.fill_rounded(line, BAR_HEIGHT / 2.0, TEXT)
}
