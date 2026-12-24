//! Where everything in the settings window is.
//!
//! The numbers are those of the original on a screen at 150%, where they were
//! measured. At any scale every edge lies on a whole pixel.

use nilam_core::layout::CardId;

use super::form::{CLOCKS, Control, Form, Screens, UNITS};
use crate::platform::canvas::{Area, Family, Font, Weight};

pub const FOOTER_HEIGHT: f32 = 65.333;
pub const SCROLL_BAR_WIDTH: f32 = 14.0;
pub const PLACE_HEIGHT: f32 = 37.333;

const MARGIN: f32 = 32.0;
const CARD_HEIGHT: f32 = 68.0;
const GAP: f32 = 4.0;
/// How much one line of small text more makes a card taller.
const SMALL_LINE: f32 = 16.667;
/// From a card's edges to its content.
const TEXT_LEFT: f32 = 57.333;
const INNER_RIGHT: f32 = 16.667;
const TITLE_TOP: f32 = 14.667;

const SLIDER_WIDTH: f32 = 200.0;
const VALUE_WIDTH: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Heading,
    Intro,
    Section,
    Title,
    Small,
    /// The value beside a slider, which ends where its area does.
    Value,
}

impl Style {
    pub const fn font(self) -> Font {
        let (size, weight) = match self {
            Self::Heading => (28.0, Weight::SemiBold),
            Self::Section => (14.0, Weight::SemiBold),
            Self::Intro | Self::Title | Self::Value => (14.0, Weight::Regular),
            Self::Small => (12.0, Weight::Regular),
        };
        Font {
            family: Family::Text,
            size,
            weight,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// The background of a setting. If it belongs to a control, all of it can be
    /// clicked on.
    Card,
    Text(String, Style),
    /// Cut off where its area ends.
    Line(String, Style),
    Link(&'static str, Style),
    /// The icon of a setting.
    Glyph(char),
    /// With or without a word for its state.
    Switch {
        word: bool,
    },
    ChoiceBox,
    Choice(&'static str),
    Button {
        text: &'static str,
        is_accent: bool,
    },
    /// A button without a frame.
    Bare(char),
    Input(&'static str),
    Places,
    Slider,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub area: Area,
    pub look: Look,
    pub control: Option<Control>,
}

/// Things that belong together: a setting, or a line of text between them.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub area: Area,
    pub is_enabled: bool,
    pub parts: Vec<Part>,
}

/// The blocks from top to bottom. Those of the page scroll; the footer does not,
/// and its place is that in the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub blocks: Vec<Block>,
    pub height: f32,
    pub footer: Vec<Part>,
    /// The part of the window the page is seen through.
    pub view: Area,
    pub has_scroll_bar: bool,
}

/// The width a text takes, and how many lines, if it must not be wider than this.
pub type Measure<'a> = &'a dyn Fn(&str, Style, f32) -> (f32, usize);

/// Puts things on whole pixels.
#[derive(Clone, Copy)]
pub struct Grid(pub f32);

impl Grid {
    /// To the nearest whole pixel, and from between two to the even one, as WPF does.
    pub fn snap(self, dip: f32) -> f32 {
        (dip * self.0).round_ties_even() / self.0
    }

    /// The same, but from between two pixels to the next one: so WPF puts things
    /// into the middle.
    pub fn half_up(self, dip: f32) -> f32 {
        (dip * self.0).round() / self.0
    }

    pub fn area(self, left: f32, top: f32, width: f32, height: f32) -> Area {
        let (left, top) = (self.snap(left), self.snap(top));
        Area::new(left, top, self.snap(width), self.snap(height))
    }

    /// A thin line: one unit, and never less than a pixel.
    pub fn hair(self) -> f32 {
        self.0.round().max(1.0) / self.0
    }
}

pub fn arrange(form: &Form, (width, height): (f32, f32), grid: Grid, measure: Measure) -> Page {
    let footer_top = (height - grid.snap(FOOTER_HEIGHT)).max(0.0);
    let page = |has_scroll_bar: bool| {
        let bar = if has_scroll_bar { SCROLL_BAR_WIDTH } else { 0.0 };
        let mut maker = Maker {
            form,
            grid,
            measure,
            right: grid.snap(width - bar - MARGIN),
            y: 0.0,
            blocks: Vec::new(),
        };
        maker.page();
        Page {
            height: grid.snap(maker.y + MARGIN),
            blocks: maker.blocks,
            footer: footer(width, footer_top, grid),
            view: Area::new(0.0, 0.0, width, footer_top),
            has_scroll_bar,
        }
    };
    let without = page(false);
    if without.height <= footer_top {
        without
    } else {
        page(true)
    }
}

fn footer(width: f32, top: f32, grid: Grid) -> Vec<Part> {
    const WIDTH: f32 = 120.0;
    let button = |left: f32, text, control, is_accent| Part {
        area: grid.area(left, top + 17.333, WIDTH, 32.0),
        look: Look::Button { text, is_accent },
        control: Some(control),
    };
    let cancel = width - MARGIN - WIDTH;
    vec![
        button(cancel - 8.0 - WIDTH, "Save", Control::Save, true),
        button(cancel, "Cancel", Control::Cancel, false),
    ]
}

struct Maker<'a> {
    form: &'a Form,
    grid: Grid,
    measure: Measure<'a>,
    /// Where the cards end.
    right: f32,
    /// Where the next block begins.
    y: f32,
    blocks: Vec<Block>,
}

/// A setting that is being put together.
struct Card {
    area: Area,
    is_enabled: bool,
    parts: Vec<Part>,
}

impl Card {
    fn add(&mut self, area: Area, look: Look, control: impl Into<Option<Control>>) {
        self.parts.push(Part {
            area,
            look,
            control: control.into(),
        });
    }

    fn bottom(&self) -> f32 {
        self.area.top + self.area.height
    }
}

impl Maker<'_> {
    fn page(&mut self) {
        self.y = 20.0;
        self.text("Settings", Style::Heading, MARGIN, 37.333);
        self.y += 4.0;
        self.text(
            "Choose what your desktop widgets show and how they look",
            Style::Intro,
            MARGIN + self.grid.hair(),
            20.0,
        );

        self.section("Widgets");
        self.tiles();
        self.section("Weather and clock");
        self.location();
        let follows = "Automatic follows your region";
        self.choices(
            '\u{e9ca}',
            "Temperature",
            follows,
            &UNITS.map(|(u, text, _)| (Control::Unit(u), text)),
        );
        self.choices(
            '\u{e823}',
            "Time format",
            follows,
            &CLOCKS.map(|(c, text, _)| (Control::Clock(c), text)),
        );
        self.section("Media card");
        self.switch(
            Control::IdlePhotos,
            '\u{e8b9}',
            "Show pictures while nothing is playing",
            "The card cycles through photos from a folder when it is idle",
        );
        self.folder();
        self.section("Brightness");
        self.brightness();
        self.section("Taskbar");
        self.switch(
            Control::ClearTaskbar,
            '\u{e771}',
            "Clear taskbar on the desktop",
            self.form
                .around
                .taskbar_problem
                .unwrap_or("See-through on each screen while nothing is open there"),
        );
        self.section("Launcher");
        self.switch(
            Control::Launcher,
            '\u{e721}',
            "Search apps with Alt+Space",
            "Type part of a name and press Enter to open it",
        );
        self.section("General");
        self.slider(
            Control::Opacity,
            '\u{e790}',
            "Card opacity",
            "How solid the card backgrounds are",
        );
        self.switch(
            Control::Startup,
            '\u{e7e8}',
            "Start with Windows",
            "Show the widgets as soon as you sign in",
        );
        self.section("About");
        self.about();
    }

    // ---- between the cards --------------------------------------------------------

    fn text(&mut self, text: &str, style: Style, left: f32, line_height: f32) {
        let left = self.grid.snap(left);
        let (_, lines) = (self.measure)(text, style, self.right - left);
        let area = self
            .grid
            .area(left, self.y, self.right - left, line_height * count(lines));
        self.y = area.top + area.height;
        self.blocks.push(Block {
            area,
            is_enabled: true,
            parts: vec![Part {
                area,
                look: Look::Text(text.to_owned(), style),
                control: None,
            }],
        });
    }

    fn section(&mut self, title: &str) {
        self.y += 28.0;
        self.text(title, Style::Section, MARGIN + self.grid.hair(), 20.0);
        self.y += 8.0;
    }

    // ---- cards --------------------------------------------------------------------

    /// A card of the usual kind, with its icon and its texts, which end at `right`.
    fn card(&self, glyph: char, title: &str, description: &str, right: f32) -> Card {
        let left = self.grid.snap(MARGIN + TEXT_LEFT);
        let width = right - left;
        let (_, title_lines) = (self.measure)(title, Style::Title, width);
        let (_, lines) = (self.measure)(description, Style::Small, width);
        let title_height = 20.0 * count(title_lines);
        let more = title_height - 20.0 + SMALL_LINE * (count(lines) - 1.0);
        let area = self
            .grid
            .area(MARGIN, self.y, self.right - MARGIN, CARD_HEIGHT + more);
        let mut card = Card {
            area,
            is_enabled: true,
            parts: Vec::new(),
        };
        card.add(area, Look::Card, None);
        self.glyph(&mut card, glyph, MARGIN, 24.667 + more / 2.0);
        let top = area.top + TITLE_TOP;
        let text = |top, height| self.grid.area(left, top, width, height);
        card.add(
            text(top, title_height),
            Look::Text(title.to_owned(), Style::Title),
            None,
        );
        let small = Look::Text(description.to_owned(), Style::Small);
        card.add(
            text(top + title_height + 1.333, SMALL_LINE * count(lines)),
            small,
            None,
        );
        card
    }

    /// The icon of a card that starts at `left`.
    fn glyph(&self, card: &mut Card, glyph: char, left: f32, top: f32) {
        let area = self.grid.area(left + 19.333, card.area.top + top, 20.0, 18.0);
        card.add(area, Look::Glyph(glyph), None);
    }

    /// Something `height` tall at the right end of a card, in the middle.
    fn at_right(&self, card: &Card, from_right: f32, width: f32, top: f32, height: f32) -> Area {
        let more = (card.area.height - CARD_HEIGHT) / 2.0;
        let left = self.right - INNER_RIGHT - from_right - width;
        let top = card.area.top + self.grid.half_up(top + more);
        self.grid.area(left, top, width, height)
    }

    fn finish(&mut self, card: Card) {
        self.y = card.bottom() + GAP;
        self.blocks.push(Block {
            area: card.area,
            is_enabled: card.is_enabled,
            parts: card.parts,
        });
    }

    fn tiles(&mut self) {
        const TILES: [(CardId, char, &str, &str); 7] = [
            (CardId::Clock, '\u{e823}', "Clock", "Time and date"),
            (CardId::Weather, '\u{e706}', "Weather", "Conditions for your city"),
            (CardId::Media, '\u{e8d6}', "Media", "Now playing and controls"),
            (CardId::System, '\u{e9d9}', "System", "Processor, memory and disk"),
            (CardId::Battery, '\u{e83f}', "Battery", "Charge and power state"),
            (CardId::Notes, '\u{e70b}', "Notes", "A scratchpad on the desktop"),
            (
                CardId::DayBanner,
                '\u{e787}',
                "Day banner",
                "The weekday in large letters",
            ),
        ];
        let pitch = (self.right - MARGIN - GAP) / 2.0 + GAP;
        for (index, (id, glyph, title, description)) in TILES.into_iter().enumerate() {
            let is_right = index % 2 == 1;
            let control = Control::Card(id);
            let is_enabled = self.form.is_enabled(control);
            let description = if is_enabled {
                description
            } else {
                "No battery in this PC"
            };
            let left = MARGIN + if is_right { pitch } else { 0.0 };
            let area = self.grid.area(left, self.y, pitch - GAP, CARD_HEIGHT);
            let mut card = Card {
                area,
                is_enabled,
                parts: Vec::new(),
            };
            card.add(area, Look::Card, control);
            let at = |x: f32, y: f32, width: f32, height: f32| {
                self.grid.area(area.left + x, area.top + y, width, height)
            };
            // In one column with the icons and texts of the settings below.
            self.glyph(&mut card, glyph, left, 24.667);
            let track = area.width - INNER_RIGHT - 40.0;
            let width = track - 16.0 - TEXT_LEFT;
            for (text, style, top, height) in [
                (title, Style::Title, TITLE_TOP, 20.0),
                (description, Style::Small, TITLE_TOP + 21.333, 16.0),
            ] {
                card.add(
                    at(TEXT_LEFT, top, width, height),
                    Look::Line(text.to_owned(), style),
                    None,
                );
            }
            card.add(at(track, 24.0, 40.0, 20.0), Look::Switch { word: false }, control);
            let y = self.y;
            self.finish(card);
            if !is_right && index + 1 < TILES.len() {
                self.y = y;
            }
        }
        self.y -= 2.0;
    }

    fn switch(&mut self, control: Control, glyph: char, title: &str, description: &str) {
        let right = self.right - INNER_RIGHT - 76.0 - 16.0;
        let mut card = self.card(glyph, title, description, right);
        card.is_enabled = self.form.is_enabled(control);
        if let Some(background) = card.parts.first_mut() {
            background.control = Some(control);
        }
        let track = self.at_right(&card, 0.0, 40.0, 24.0, 20.0);
        card.add(track, Look::Switch { word: true }, control);
        self.finish(card);
    }

    fn choices(&mut self, glyph: char, title: &str, description: &str, choices: &[(Control, &'static str)]) {
        let widths = choices.iter().map(|(_, text)| {
            let (width, _) = (self.measure)(text, Style::Title, f32::MAX);
            self.grid.snap((width + 28.0).max(56.0))
        });
        let widths: Vec<f32> = widths.collect();
        let all = widths.iter().sum::<f32>() + 6.0;
        let mut card = self.card(glyph, title, description, self.right - INNER_RIGHT - all - 16.0);
        let around = self.at_right(&card, 0.0, all, 16.0, 35.333);
        card.add(around, Look::ChoiceBox, None);
        let mut left = around.left + 2.667;
        for ((control, text), width) in choices.iter().zip(widths) {
            let area = self.grid.area(left, around.top + 2.667, width, 29.333);
            card.add(area, Look::Choice(text), *control);
            left += width;
        }
        self.finish(card);
    }

    fn slider(&mut self, control: Control, glyph: char, title: &str, description: &str) {
        let right = self.right - INNER_RIGHT - SLIDER_WIDTH - 12.0 - VALUE_WIDTH - 16.0;
        let Some(scale) = self.form.scale(control) else {
            // Only a display that cannot be changed.
            let card = self.card(glyph, title, description, self.right - INNER_RIGHT);
            return self.finish(card);
        };
        let mut card = self.card(glyph, title, description, right);
        let value = self.at_right(&card, SLIDER_WIDTH + 12.0, VALUE_WIDTH, 23.333, 20.0);
        card.add(value, Look::Line(format!("{}%", scale.value), Style::Value), None);
        let slider = self.at_right(&card, 0.0, SLIDER_WIDTH, 17.333, 32.0);
        card.add(slider, Look::Slider, control);
        self.finish(card);
    }

    /// Makes a card higher by what was put below its texts.
    fn grow(&self, card: &mut Card, bottom: f32) {
        card.area.height = self.grid.snap(bottom + 15.333 - card.area.top);
        if let Some(background) = card.parts.first_mut() {
            background.area = card.area;
        }
    }

    fn location(&mut self) {
        let form = self.form;
        let end = self.right - INNER_RIGHT;
        let mut card = self.card('\u{e774}', "Location", &form.place, end);
        // The icon stays beside the title, however much there is below.
        card.parts.retain(|part| !matches!(part.look, Look::Glyph(_)));
        self.glyph(&mut card, '\u{e774}', MARGIN, 24.667);
        let left = self.grid.snap(MARGIN + TEXT_LEFT);
        let input = self.grid.area(left, card.bottom() - 4.0, end - left, 32.0);
        card.add(input, Look::Input("Search for a city"), Control::City);
        let search = self.grid.area(end - 34.667, input.top + 2.667, 32.0, 26.0);
        card.add(search, Look::Bare('\u{e721}'), Control::Search);
        let mut bottom = input.top + input.height;
        if let Some(status) = &form.search_status {
            let (_, lines) = (self.measure)(status, Style::Small, end - left);
            let area = self
                .grid
                .area(left, bottom + 8.0, end - left, SMALL_LINE * count(lines));
            card.add(area, Look::Text(status.clone(), Style::Small), None);
            bottom = area.top + area.height;
        }
        if form.shows_places {
            const MOST: f32 = 170.0;
            let height = (PLACE_HEIGHT * count(form.places.len()) + 2.667).min(MOST);
            let area = self.grid.area(left, bottom + 6.0, end - left, height);
            card.add(area, Look::Places, Control::Places);
            bottom = area.top + area.height;
        }
        self.grow(&mut card, bottom);
        self.finish(card);
    }

    fn folder(&mut self) {
        let end = self.right - INNER_RIGHT;
        let mut card = self.card('\u{e8b7}', "Picture folder", "", end);
        card.is_enabled = self.form.is_enabled(Control::Folder);
        // It has no description, and the icon is level with the title.
        card.parts.pop();
        card.parts.retain(|part| !matches!(part.look, Look::Glyph(_)));
        self.glyph(&mut card, '\u{e8b7}', MARGIN, 16.0);
        let left = self.grid.snap(MARGIN + TEXT_LEFT);
        let top = card.area.top + 44.667;
        let browse = self.grid.area(end - 96.0, top, 96.0, 32.0);
        let button = Look::Button {
            text: "Browse",
            is_accent: false,
        };
        card.add(browse, button, Control::Browse);
        let input = self.grid.area(left, top, browse.left - 8.0 - left, 32.0);
        card.add(input, Look::Input(""), Control::Folder);
        self.grow(&mut card, input.top + input.height);
        self.finish(card);
    }

    fn brightness(&mut self) {
        let form = self.form;
        let status = match &form.screens {
            Screens::Looking => "Looking for your displays...",
            Screens::Unreadable => "Your displays could not be read.",
            Screens::Found(screens) if screens.is_empty() => "No displays were found.",
            Screens::Found(_) => "Changes show as you drag. Cancel puts them back.",
        };
        self.y -= 2.0;
        self.text(status, Style::Small, MARGIN + self.grid.hair(), SMALL_LINE);
        self.y += 10.0;
        for (index, screen) in form.screens().iter().enumerate() {
            self.slider(
                Control::Brightness(index),
                '\u{e706}',
                &screen.name,
                &screen.detail,
            );
        }
    }

    fn about(&mut self) {
        const FOLDER: &str = "Open settings folder";
        const CREDIT: &str = "Weather data by Open-Meteo.com";
        let width = |text, style| {
            let (width, _) = (self.measure)(text, style, f32::MAX);
            self.grid.snap(width)
        };
        let link = width(FOLDER, Style::Title);
        let version = format!("Nilam {}", env!("CARGO_PKG_VERSION"));
        let mut card = self.card(
            '\u{e946}',
            &version,
            CREDIT,
            self.right - INNER_RIGHT - link - 16.0,
        );
        let mut credit = card.parts.pop().map_or(card.area, |part| part.area);
        credit.width = width(CREDIT, Style::Small);
        let folder = self.at_right(&card, 0.0, link, 24.0, 20.0);
        card.add(folder, Look::Link(FOLDER, Style::Title), Control::OpenFolder);
        card.add(credit, Look::Link(CREDIT, Style::Small), Control::Credit);
        self.finish(card);
    }
}

#[expect(clippy::cast_precision_loss, reason = "a handful of lines")]
fn count(lines: usize) -> f32 {
    lines.max(1) as f32
}

impl Page {
    /// Every part with where it is in the window, if the page is scrolled this far.
    pub fn parts(&self, scrolled: f32) -> impl DoubleEndedIterator<Item = (&Part, Area, bool)> {
        let page = self.blocks.iter().flat_map(move |block| {
            block
                .parts
                .iter()
                .map(move |part| (part, moved(part.area, -scrolled), block.is_enabled))
        });
        page.chain(self.footer.iter().map(|part| (part, part.area, true)))
    }

    /// The parts that are controls, in the order the Tab key goes through them.
    /// Each has all of the area that can be clicked on.
    pub fn controls(&self) -> impl DoubleEndedIterator<Item = (Control, Area)> {
        self.parts(0.0)
            .filter(|(part, ..)| !matches!(part.look, Look::Switch { .. }))
            .filter_map(|(part, area, _)| Some((part.control?, area)))
    }

    pub fn area_of(&self, control: Control) -> Option<Area> {
        self.controls()
            .find(|(this, _)| *this == control)
            .map(|(_, area)| area)
    }

    pub fn is_in_footer(control: Control) -> bool {
        matches!(control, Control::Save | Control::Cancel)
    }

    /// What is at a place in the window.
    pub fn at(&self, (x, y): (f32, f32), scrolled: f32) -> Option<Control> {
        let is_footer = y >= self.view.top + self.view.height;
        let hits = |(part, area, _): &(&Part, Area, bool)| {
            part.control
                .is_some_and(|control| Self::is_in_footer(control) == is_footer)
                && area.contains((x, y))
        };
        self.parts(scrolled).rev().find(hits)?.0.control
    }
}

pub fn moved(area: Area, down: f32) -> Area {
    Area {
        top: area.top + down,
        ..area
    }
}

#[cfg(test)]
mod tests {
    use nilam_core::settings::Settings;

    use super::super::form::Screen;
    use super::super::form::tests::{place, surroundings};
    use super::*;

    /// Every letter is half as wide as it is high.
    fn measure(text: &str, style: Style, width: f32) -> (f32, usize) {
        let all = count(text.chars().count()) * style.font().size / 2.0;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few lines"
        )]
        let lines = (all / width).ceil() as usize;
        (all.min(width), lines)
    }

    fn form() -> Form {
        let mut form = Form::new(Settings::default(), surroundings());
        let screen = |percent| Screen::new("Display 1".to_owned(), "External monitor".to_owned(), percent);
        form.screens = Screens::Found(vec![screen(Some(35)), screen(None)]);
        form
    }

    fn page(form: &Form, scale: f32) -> Page {
        arrange(form, (665.333, 780.0), Grid(scale), &measure)
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.4
    }

    #[test]
    fn cards_are_where_the_original_has_them() {
        let page = page(&form(), 1.5);
        assert!(
            page.has_scroll_bar && near(page.height, 1803.333),
            "{}",
            page.height
        );
        for (control, left, top, width, height) in [
            (Control::Card(CardId::Clock), 32.0, 137.333, 292.0, 68.0),
            (Control::Card(CardId::DayBanner), 32.0, 353.333, 292.0, 68.0),
            (Control::Card(CardId::Notes), 328.0, 281.333, 292.0, 68.0),
            (Control::City, 89.333, 543.333, 513.333, 32.0),
            (Control::Search, 568.0, 546.0, 32.0, 26.0),
            (Control::IdlePhotos, 32.0, 794.667, 587.333, 68.0),
            (Control::Folder, 89.333, 911.333, 409.333, 32.0),
            (Control::Browse, 506.667, 911.333, 96.0, 32.0),
            (Control::Brightness(0), 402.667, 1060.667, 200.0, 32.0),
            (Control::ClearTaskbar, 32.0, 1243.333, 587.333, 68.0),
            (Control::Opacity, 402.667, 1516.667, 200.0, 32.0),
            (Control::Startup, 32.0, 1571.333, 587.333, 68.0),
            (Control::Save, 385.333, 732.0, 120.0, 32.0),
            (Control::Cancel, 513.333, 732.0, 120.0, 32.0),
        ] {
            let area = page.area_of(control).unwrap();
            let is = near(area.left, left)
                && near(area.top, top)
                && near(area.width, width)
                && near(area.height, height);
            assert!(is, "{control:?}: {area:?}");
        }
    }

    #[test]
    fn everything_is_on_whole_pixels_and_nothing_overlaps() {
        let mut form = form();
        form.places = vec![place("Kozhikode", "India"); 8];
        form.shows_places = true;
        form.search_status = Some("Searching...".to_owned());
        for scale in [1.0, 1.25, 1.5, 1.75, 2.0, 3.0] {
            let page = page(&form, scale);
            for (part, area, _) in page.parts(0.0) {
                for edge in [
                    area.left,
                    area.top,
                    area.left + area.width,
                    area.top + area.height,
                ] {
                    let pixels = edge * scale;
                    assert!((pixels - pixels.round()).abs() < 0.02, "{scale}: {part:?}");
                }
            }
            let cards = page.blocks.iter().filter(|block| block.parts.len() > 1);
            let cards: Vec<_> = cards.map(|block| block.area).collect();
            for (index, a) in cards.iter().enumerate() {
                for b in cards.iter().skip(index + 1) {
                    let apart = a.left + a.width <= b.left || a.top + a.height <= b.top;
                    assert!(apart, "{scale}: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn controls_come_in_the_order_of_the_tab_key() {
        let mut form = form();
        form.places = vec![place("Kozhikode", "India")];
        form.shows_places = true;
        let order: Vec<Control> = page(&form, 1.0).controls().map(|(control, _)| control).collect();
        let mut expected: Vec<Control> = CardId::ALL.map(Control::Card).to_vec();
        expected.extend([Control::City, Control::Search, Control::Places]);
        expected.extend(UNITS.map(|(unit, ..)| Control::Unit(unit)));
        expected.extend(CLOCKS.map(|(clock, ..)| Control::Clock(clock)));
        expected.extend([
            Control::IdlePhotos,
            Control::Browse,
            Control::Folder,
            Control::Brightness(0),
            Control::ClearTaskbar,
            Control::Launcher,
            Control::Opacity,
            Control::Startup,
            Control::OpenFolder,
            Control::Credit,
            Control::Save,
            Control::Cancel,
        ]);
        assert_eq!(order, expected);
    }

    #[test]
    fn long_texts_make_room_for_themselves() {
        let mut form = form();
        let before = page(&form, 1.5);
        form.around.taskbar_problem = Some(
            "Not included in this copy of Nilam - it comes with the published releases, and only for these",
        );
        let after = page(&form, 1.5);
        let height = |page: &Page| page.area_of(Control::ClearTaskbar).unwrap().height;
        assert!(near(height(&after) - height(&before), SMALL_LINE));
        assert!(near(after.height - before.height, SMALL_LINE));
    }

    #[test]
    fn a_tall_window_needs_no_scroll_bar() {
        let page = arrange(&form(), (800.0, 1900.0), Grid(1.0), &measure);
        assert!(!page.has_scroll_bar);
        let area = page.area_of(Control::Startup).unwrap();
        assert!(near(area.left + area.width, 768.0), "{area:?}");
    }

    #[test]
    fn a_click_lands_on_what_is_seen() {
        let page = page(&form(), 1.5);
        assert_eq!(page.at((40.0, 150.0), 0.0), Some(Control::Card(CardId::Clock)));
        assert_eq!(page.at((326.0, 150.0), 0.0), None);
        // The button lies on the text box.
        assert_eq!(page.at((580.0, 555.0), 0.0), Some(Control::Search));
        assert_eq!(page.at((580.0, 455.0), 100.0), Some(Control::Search));
        // A card behind the footer is not there.
        assert_eq!(page.at((400.0, 750.0), 0.0), Some(Control::Save));
        assert_eq!(page.at((100.0, 750.0), 0.0), None);
    }
}
