//! Scrolling, and where the keyboard goes next.

use std::cmp::Ordering;

use super::form::{CLOCKS, Control, Form, UNITS};
use super::page::{FOOTER_HEIGHT, Page, moved};
use crate::platform::canvas::Area;

/// How far something is scrolled that is taller than the place it is seen in.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scroll {
    pub offset: f32,
    pub view: f32,
    pub extent: f32,
}

impl Scroll {
    pub fn is_needed(&self) -> bool {
        self.extent > self.view
    }

    /// Scrolls to an offset, or as far as there is something.
    #[must_use]
    pub fn to(self, offset: f32) -> Self {
        Self {
            offset: offset.min(self.extent - self.view).max(0.0),
            ..self
        }
    }

    /// Scrolls no farther than it takes to see all from `top` to `bottom`, or if
    /// that is too much, its top.
    #[must_use]
    pub fn show(self, top: f32, bottom: f32) -> Self {
        let offset = self.offset.max(bottom - self.view).min(top);
        self.to(offset)
    }

    /// The part of a scroll bar that shows where one is.
    pub fn thumb(&self, bar: Area) -> Option<Area> {
        const SHORTEST: f32 = 8.5;
        let height = (bar.height * self.view / self.extent).max(SHORTEST);
        let way = self.offset / (self.extent - self.view);
        self.is_needed().then_some(Area {
            top: bar.top + (bar.height - height) * way,
            height,
            ..bar
        })
    }

    /// The offset for which the thumb is at `top`.
    #[must_use]
    pub fn with_thumb_at(self, bar: Area, top: f32) -> Self {
        let Some(thumb) = self.thumb(bar).filter(|thumb| thumb.height < bar.height) else {
            return self;
        };
        let way = (top - bar.top) / (bar.height - thumb.height);
        self.to(way * (self.extent - self.view))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

/// The choice of each group the keyboard was on last: the Tab key goes back there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visited([Option<Control>; 2]);

impl Visited {
    pub fn visit(&mut self, control: Control) {
        let [units, clocks] = &mut self.0;
        match control {
            Control::Unit(_) => *units = Some(control),
            Control::Clock(_) => *clocks = Some(control),
            _ => {}
        }
    }

    /// Of a group there is only one the Tab key stops at.
    fn is_stop(&self, control: Control) -> bool {
        let (visited, first) = match control {
            Control::Unit(_) => (self.0[0], Control::Unit(UNITS[0].0)),
            Control::Clock(_) => (self.0[1], Control::Clock(CLOCKS[0].0)),
            _ => return true,
        };
        visited.unwrap_or(first) == control
    }
}

/// Where the Tab key goes, round and round.
pub fn tab(
    page: &Page,
    form: &Form,
    visited: &Visited,
    from: Option<Control>,
    back: bool,
) -> Option<Control> {
    let mut all: Vec<Control> = page.controls().map(|(control, _)| control).collect();
    if back {
        all.reverse();
    }
    let here = from.and_then(|from| all.iter().position(|control| *control == from));
    let after = here.map_or(0, |here| here + 1);
    let group = from.and_then(group);
    let round = all.iter().skip(after).chain(all.iter().take(after));
    round.copied().find(|control| {
        form.is_enabled(*control)
            && visited.is_stop(*control)
            && (group.is_none() || self::group(*control) != group)
    })
}

/// Choices that belong together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Group {
    Units,
    Clocks,
}

const fn group(control: Control) -> Option<Group> {
    match control {
        Control::Unit(_) => Some(Group::Units),
        Control::Clock(_) => Some(Group::Clocks),
        _ => None,
    }
}

/// What an arrow key can come upon. The last two have more of them inside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Control(Control),
    Choices(Group),
    Page,
}

/// Where the arrow keys go, by the rules of WPF: to what is nearest in that
/// direction, out of the page into the footer and back, and at the end round to
/// the other side. A group of choices is not left.
pub struct Arrows<'a> {
    pub page: &'a Page,
    pub form: &'a Form,
    pub visited: Visited,
    /// How far the page is scrolled.
    pub offset: f32,
}

impl Arrows<'_> {
    /// `None` only if nothing at all can be used.
    pub fn next(&self, from: Control, direction: Direction) -> Option<Control> {
        let source = self.area_of(from)?;
        let beside = direction.span_beside(source);
        if let Some(group) = group(from) {
            let choices = self.choices(group);
            let next = nearest(&choices, Some(Stop::Control(from)), source, beside, direction)
                .or_else(|| enter(&choices, self.around(group)?, beside, direction))?;
            return self.resolve(next, beside, direction);
        }
        let mut place = (Stop::Control(from), source);
        if !Page::is_in_footer(from) {
            if let Some(next) = nearest(&self.in_page(), Some(place.0), source, beside, direction) {
                return self.resolve(next, beside, direction);
            }
            place = (Stop::Page, self.page.view);
        }
        let all = self.in_window();
        let next = nearest(&all, Some(place.0), place.1, beside, direction)
            .or_else(|| enter(&all, self.window(), beside, direction))?;
        self.resolve(next, beside, direction)
    }

    fn resolve(&self, stop: Stop, beside: Span, direction: Direction) -> Option<Control> {
        match stop {
            Stop::Control(control) => Some(control),
            Stop::Choices(group) => {
                let mut choices = self.choices(group).into_iter();
                choices.find_map(|(stop, _)| match stop {
                    Stop::Control(choice) if self.visited.is_stop(choice) => Some(choice),
                    _ => None,
                })
            }
            Stop::Page => {
                let next = enter(&self.in_page(), self.page.view, beside, direction)?;
                self.resolve(next, beside, direction)
            }
        }
    }

    /// Whether a control can be seen, if only a part of it. One in the footer is
    /// not in the page.
    pub fn is_seen(&self, control: Control) -> bool {
        let area = self.area_of(control);
        !Page::is_in_footer(control) && area.is_some_and(|area| area.overlaps(self.page.view))
    }

    fn area_of(&self, control: Control) -> Option<Area> {
        let area = self.page.area_of(control)?;
        Some(if Page::is_in_footer(control) {
            area
        } else {
            moved(area, -self.offset)
        })
    }

    fn usable(&self) -> impl Iterator<Item = (Control, Area)> {
        let usable = self
            .page
            .controls()
            .filter(|(control, _)| self.form.is_enabled(*control));
        usable.filter_map(|(control, _)| Some((control, self.area_of(control)?)))
    }

    fn choices(&self, group: Group) -> Vec<(Stop, Area)> {
        self.usable()
            .filter(|(control, _)| self::group(*control) == Some(group))
            .map(|(control, area)| (Stop::Control(control), area))
            .collect()
    }

    /// The area of a group of choices.
    fn around(&self, group: Group) -> Option<Area> {
        let areas = self.choices(group).into_iter().map(|(_, area)| area);
        areas.reduce(|all, area| Area {
            width: area.left + area.width - all.left,
            ..all
        })
    }

    fn in_page(&self) -> Vec<(Stop, Area)> {
        let mut stops = Vec::new();
        for (control, area) in self.usable().filter(|(control, _)| !Page::is_in_footer(*control)) {
            let stop = match group(control) {
                Some(group) => (Stop::Choices(group), self.around(group).unwrap_or(area)),
                None => (Stop::Control(control), area),
            };
            if !stops.contains(&stop) {
                stops.push(stop);
            }
        }
        stops
    }

    fn in_window(&self) -> Vec<(Stop, Area)> {
        let footer = self.usable().filter(|(control, _)| Page::is_in_footer(*control));
        let footer = footer.map(|(control, area)| (Stop::Control(control), area));
        [(Stop::Page, self.page.view)].into_iter().chain(footer).collect()
    }

    fn window(&self) -> Area {
        Area {
            height: self.page.view.height + FOOTER_HEIGHT,
            ..self.page.view
        }
    }
}

/// From where to where, on one axis.
type Span = (f32, f32);

impl Direction {
    const fn is_vertical(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }

    /// What is straight ahead has a part in this.
    fn span_beside(self, area: Area) -> Span {
        if self.is_vertical() {
            (area.left, area.left + area.width)
        } else {
            (area.top, area.top + area.height)
        }
    }

    /// On the way in this direction, where an area begins and where it ends.
    fn span_ahead(self, area: Area) -> Span {
        let (from, to) = if self.is_vertical() {
            (area.top, area.top + area.height)
        } else {
            (area.left, area.left + area.width)
        };
        match self {
            Self::Down | Self::Right => (from, to),
            Self::Up | Self::Left => (-to, -from),
        }
    }
}

/// The nearest of all that lie farther in a direction than the source.
fn nearest(
    stops: &[(Stop, Area)],
    from: Option<Stop>,
    source: Area,
    beside: Span,
    direction: Direction,
) -> Option<Stop> {
    const TOUCHING: f32 = 0.01;
    let (start, end) = direction.span_ahead(source);
    let corner = direction.span_beside(source).0;
    let others = stops.iter().filter(|(stop, _)| Some(*stop) != from);
    let distances = others.filter_map(|(stop, area)| {
        let (target, _) = direction.span_ahead(*area);
        let is_ahead = target > end - TOUCHING;
        let is_straight = is_beside(*area, beside, direction) && target > start + TOUCHING;
        let distance = Distance::new(*area, (start, corner), is_straight, direction);
        (is_ahead || is_straight).then_some((*stop, distance))
    });
    distances.min_by(|(_, a), (_, b)| a.cmp(b)).map(|(stop, _)| stop)
}

/// The first of all from the edge that one comes over in a direction.
fn enter(stops: &[(Stop, Area)], area: Area, beside: Span, direction: Direction) -> Option<Stop> {
    let edge = direction.span_ahead(area).0;
    let distances = stops.iter().map(|(stop, area)| {
        let is_straight = is_beside(*area, beside, direction);
        (
            *stop,
            Distance::new(*area, (edge, beside.0), is_straight, direction),
        )
    });
    distances.min_by(|(_, a), (_, b)| a.cmp(b)).map(|(stop, _)| stop)
}

fn is_beside(area: Area, beside: Span, direction: Direction) -> bool {
    let (from, to) = direction.span_beside(area);
    to > beside.0 && from < beside.1
}

/// What lies straight ahead is as far as the way there, and everything else as far
/// as from corner to corner, which also decides between two that are as far.
struct Distance {
    first: f32,
    corners: f32,
}

impl Distance {
    /// `from` is the place ahead and the one beside.
    fn new(to: Area, from: (f32, f32), is_straight: bool, direction: Direction) -> Self {
        let ahead = direction.span_ahead(to).0 - from.0;
        let corners = ahead.hypot(direction.span_beside(to).0 - from.1);
        Self {
            first: if is_straight { ahead } else { corners },
            corners,
        }
    }

    fn cmp(&self, other: &Self) -> Ordering {
        let first = self.first.total_cmp(&other.first);
        first.then(self.corners.total_cmp(&other.corners))
    }
}

#[cfg(test)]
mod tests {
    use nilam_core::layout::CardId;
    use nilam_core::settings::{ClockChoice, Settings, UnitChoice};

    use super::super::form::tests::surroundings;
    use super::super::form::{Screen, Screens};
    use super::super::page::{Grid, arrange};
    use super::*;

    fn window() -> (Form, Page) {
        let form = Form::new(Settings::default(), surroundings());
        let page = arrange(&form, (665.0, 780.0), Grid(1.0), &|_, _, _| (50.0, 1));
        (form, page)
    }

    #[test]
    fn scrolling_ends_where_the_page_does() {
        let scroll = Scroll {
            offset: 0.0,
            view: 100.0,
            extent: 400.0,
        };
        assert_eq!([scroll.to(-5.0).offset, scroll.to(500.0).offset], [0.0, 300.0]);
        assert_eq!(scroll.show(120.0, 160.0).offset, 60.0);
        assert_eq!(scroll.to(200.0).show(120.0, 160.0).offset, 120.0);
        assert_eq!(scroll.show(120.0, 300.0).offset, 120.0);

        let bar = Area::new(0.0, 10.0, 14.0, 80.0);
        assert_eq!(
            scroll.to(150.0).thumb(bar),
            Some(Area::new(0.0, 40.0, 14.0, 20.0))
        );
        assert_eq!(scroll.with_thumb_at(bar, 40.0).offset, 150.0);
        let short = Scroll {
            extent: 90.0,
            ..scroll
        };
        assert_eq!((short.thumb(bar), short.to(5.0).offset), (None, 0.0));
    }

    #[test]
    fn tab_goes_round_and_stops_once_in_a_group() {
        let (mut form, page) = window();
        let mut visited = Visited::default();
        form.press(Control::IdlePhotos);
        let mut order = Vec::new();
        let mut at = None;
        for _ in 0..18 {
            at = tab(&page, &form, &visited, at, false);
            order.push(at.unwrap());
        }
        let cards = CardId::ALL.into_iter().filter(|card| *card != CardId::Battery);
        let mut expected: Vec<Control> = cards.map(Control::Card).collect();
        expected.extend([
            Control::City,
            Control::Search,
            Control::Unit(UnitChoice::Auto),
            Control::Clock(ClockChoice::Auto),
            Control::IdlePhotos,
            Control::ClearTaskbar,
            Control::Launcher,
            Control::Opacity,
            Control::Startup,
            Control::OpenFolder,
            Control::Credit,
            Control::Save,
        ]);
        assert_eq!(order, expected);

        let from = |control, back| tab(&page, &form, &visited, Some(control), back);
        assert_eq!(from(Control::Cancel, false), Some(Control::Card(CardId::Clock)));
        assert_eq!(from(Control::Card(CardId::Clock), true), Some(Control::Cancel));
        // Out of a group from its middle, and back to where one was in it.
        let fahrenheit = Control::Unit(UnitChoice::Fahrenheit);
        assert_eq!(from(fahrenheit, false), Some(Control::Clock(ClockChoice::Auto)));
        assert_eq!(
            from(Control::Unit(UnitChoice::Celsius), true),
            Some(Control::Search)
        );
        visited.visit(fahrenheit);
        assert_eq!(
            tab(&page, &form, &visited, Some(Control::Search), false),
            Some(fahrenheit)
        );
    }

    /// Every answer here is the original's own.
    #[test]
    #[expect(clippy::too_many_lines, reason = "most of it is a table")]
    fn arrows_go_where_the_original_goes() {
        let mut around = surroundings();
        around.has_battery = true;
        let mut form = Form::new(Settings::default(), around);
        form.screens = Screens::Found(vec![Screen::new("a".to_owned(), "b".to_owned(), Some(21))]);
        let page = arrange(&form, (665.333, 666.667), Grid(1.5), &|text, _, _| {
            let width = match text {
                "Weather data by Open-Meteo.com" => 184.0,
                "Open settings folder" => 126.0,
                _ => 64.0,
            };
            (width, 1)
        });
        let [clock, weather, media, system, battery, notes, banner] = CardId::ALL.map(Control::Card);
        let unit = Control::Unit;
        let (automatic, celsius, fahrenheit) = (
            unit(UnitChoice::Auto),
            unit(UnitChoice::Celsius),
            unit(UnitChoice::Fahrenheit),
        );
        let clocks = Control::Clock(ClockChoice::Auto);
        let (folder, credit) = (Control::OpenFolder, Control::Credit);
        let (save, cancel) = (Control::Save, Control::Cancel);
        // Up, down, left and right.
        for (from, to) in [
            (weather, [None, Some(system), Some(clock), Some(clock)]),
            (clock, [None, Some(media), Some(weather), Some(weather)]),
            (media, [Some(clock), Some(battery), Some(system), Some(system)]),
            (system, [Some(weather), Some(notes), Some(media), Some(media)]),
            (battery, [Some(media), Some(banner), Some(notes), Some(notes)]),
            (
                notes,
                [Some(system), Some(Control::City), Some(battery), Some(battery)],
            ),
            (
                banner,
                [Some(battery), Some(Control::City), Some(notes), Some(notes)],
            ),
            (
                Control::Search,
                [Some(notes), Some(automatic), Some(banner), Some(Control::City)],
            ),
            (
                automatic,
                [Some(automatic), Some(automatic), Some(fahrenheit), Some(celsius)],
            ),
            (
                celsius,
                [Some(celsius), Some(celsius), Some(automatic), Some(fahrenheit)],
            ),
            (
                Control::IdlePhotos,
                [
                    Some(clocks),
                    None,
                    Some(Control::IdlePhotos),
                    Some(Control::IdlePhotos),
                ],
            ),
            (
                Control::Browse,
                [
                    Some(Control::IdlePhotos),
                    None,
                    Some(Control::Folder),
                    Some(Control::Folder),
                ],
            ),
            (
                Control::Startup,
                [
                    Some(Control::Opacity),
                    None,
                    Some(Control::Startup),
                    Some(Control::Startup),
                ],
            ),
            (folder, [Some(Control::Startup), None, Some(credit), Some(credit)]),
            (
                credit,
                [Some(Control::Startup), None, Some(folder), Some(Control::Opacity)],
            ),
            (save, [Some(folder), Some(weather), Some(cancel), Some(cancel)]),
            (cancel, [Some(folder), Some(weather), Some(save), Some(save)]),
        ] {
            // As far down as it takes to see it, and for the footer to the end.
            let area = page.area_of(from).unwrap();
            let scroll = Scroll {
                offset: 0.0,
                view: page.view.height,
                extent: page.height,
            };
            let scroll = if Page::is_in_footer(from) {
                scroll.to(f32::MAX)
            } else {
                scroll.show(area.top, area.top + area.height)
            };
            let arrows = Arrows {
                page: &page,
                form: &form,
                visited: Visited::default(),
                offset: scroll.offset,
            };
            let all = [Direction::Up, Direction::Down, Direction::Left, Direction::Right];
            for (direction, to) in all.into_iter().zip(to) {
                let next = arrows.next(from, direction);
                match to {
                    Some(_) => assert_eq!(next, to, "{from:?} {direction:?}"),
                    // The original only scrolled, as what is next was not in sight.
                    None => assert!(!arrows.is_seen(next.unwrap()), "{from:?} {direction:?}"),
                }
            }
        }
    }
}
