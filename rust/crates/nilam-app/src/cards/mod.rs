//! The cards: what each one shows, and what it does when something happens.

mod battery;
mod clock;
mod day_banner;
mod media;
mod notes;
mod photos;
#[cfg(test)]
mod samples;
mod system;
mod weather;

use std::rc::Rc;

use nilam_core::layout::CardId;
use nilam_core::settings::Settings;
use nilam_core::store::StateDir;
use windows::core::Result;

use crate::platform::canvas::{Area, Canvas, Color, Family, Font, Line, Weight};
use crate::platform::edit::EditBox;
use crate::platform::machine::Reading;
use crate::platform::shadow::Shadow;
use crate::platform::window::{Cursor, MenuItem, Pointer, Window};
use crate::theme::Theme;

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

const CAPTION: Font = text(11.0, Weight::SemiBold);
const BORDER: f32 = 1.0;
const CORNER: f32 = 20.0;
const PADDING: f32 = 18.0;
const PADDING_TOP: f32 = 16.0;
/// Where the content of a card starts.
const LEFT: f32 = BORDER + PADDING;
const TOP: f32 = BORDER + PADDING_TOP;

const TRACK: Color = Color::argb(0x1fff_ffff);
const AQUA: Color = Color::argb(0xff8f_e8d8);
const SKY: Color = Color::argb(0xff87_cefa);
const LAVENDER: Color = Color::argb(0xffc4_b5fd);
const PINK: Color = Color::argb(0xfff9_b8d8);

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

/// Draws rows of text from the top down.
struct Rows<'a, 'b> {
    canvas: &'a Canvas<'b>,
    left: f32,
    y: f32,
}

impl Rows<'_, '_> {
    /// One more row, `indent` to the right and `above` below the last one.
    fn add(&mut self, line: &Line, color: Color, indent: f32, above: f32) -> Result<()> {
        self.y += above;
        self.canvas.draw(line, self.left + indent, self.y, color)?;
        self.y += line.height;
        Ok(())
    }
}

/// A bar over the whole width of a small card, `percent` of it lit.
fn bar(
    canvas: &Canvas,
    card: CardId,
    y: f32,
    height: f32,
    radius: f32,
    percent: i32,
    color: Color,
) -> Result<()> {
    /// The full length of the lit part is a little more than there is room for.
    const FULL: f32 = 124.0;
    let room = Area::new(LEFT, y, size(card).0 - 2.0 * LEFT, height);
    canvas.fill_rounded(room, radius, TRACK)?;
    #[expect(clippy::cast_precision_loss, reason = "0 to 100")]
    let lit = FULL * percent.clamp(0, 100) as f32 / 100.0;
    if lit <= 0.0 {
        return Ok(());
    }
    canvas.clipped(room, |canvas| {
        canvas.fill_rounded(Area { width: lit, ..room }, radius, color)
    })
}
