//! The settings window.
//!
//! It runs in a process of its own, `Nilam.exe --settings`, which ends when the
//! window closes: a large window takes memory that would otherwise stay with the
//! widgets for good. The two share `settings.json` and two events. One brings a
//! window that is already open to the front, the other tells the widgets that
//! something was saved.

mod dimmer;
mod file;
mod form;
mod movement;
mod page;
mod paint;
mod startup;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use nilam_core::layout::CardId;
use nilam_core::nls::Culture;
use nilam_core::palette::{Palette, shade};
use nilam_core::store::StateDir;
use nilam_core::weather::{self, GeoPlace};
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::core::Result;

use self::dimmer::Dimmer;
pub use self::file::{default_pictures, load};
use self::form::{CLOCKS, Control, Deed, Form, Screen, Screens, Slide, Surroundings, UNITS};
use self::movement::{Arrows, Direction, Scroll, Visited};
use self::page::{FOOTER_HEIGHT, Grid, Look, Page, moved};
use self::paint::{Attention, Hovered, Scene};
use crate::edit_menu;
use crate::log;
use crate::platform::access::{self, Change, Kind, Node, Range, Request};
use crate::platform::background::Background;
use crate::platform::canvas::{Area, Color, Painter};
use crate::platform::edit::{EditBox, Lines, Style};
use crate::platform::signal::Event;
use crate::platform::taskbar::Helper;
use crate::platform::window::{self, Cursor, Handler, Input, Key, News, PaintRequest, Pointer, Window};
use crate::platform::{display, machine, registry, shell};

const TITLE: &str = "Nilam settings";

/// All of the window, in device-independent pixels.
const WIDTH: f64 = 680.0;
const HEIGHT: f64 = 820.0;
const MIN_WIDTH: f64 = 600.0;
const MIN_HEIGHT: f64 = 440.0;

/// Goes on with what a held mouse button does.
const REPEAT: usize = 1;
const FIRST_REPEAT_MS: u32 = 500;
const NEXT_REPEAT_MS: u32 = 33;

/// One line of three, and what a notch of the wheel is worth.
const LINE: f32 = 16.0;
const NOTCH: f32 = 3.0 * LINE;

/// Shows the window and returns when it was closed. `show` brings it to the
/// front, and `reload` is the name of the event the widgets wait for.
pub fn run(state: StateDir, show: &Event, reload: String) -> Result<()> {
    let settings = Rc::new(SettingsWindow::new(state, reload)?);
    let handler = window::set_handler(settings.clone());
    settings.window.show_and_activate();
    settings.find_displays();
    window::run_messages(&[show], |_| {
        settings.window.restore();
        true
    })?;
    settings.finish();
    drop(handler);
    Ok(())
}

/// What arrives from other threads.
enum Found {
    Screens(Vec<Screen>),
    /// The answer to a search for a city, if there was one.
    Places(String, Option<Vec<GeoPlace>>),
}

/// What the mouse does until its button is let go.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Held {
    Nothing,
    /// A control, which is used if the button is let go on it.
    Control(Control),
    /// The text in a text box.
    Text(Control),
    /// The thumb of a slider or of a scroll bar, this far from its beginning.
    Slider(Control, f32),
    Bar(Bar, f32),
    /// The place beside a thumb, which moves towards it page by page.
    BesideSlider(Control, f32),
    BesideBar(Bar, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bar {
    Page,
    Places,
}

/// The two text boxes, which know their colours from the start.
struct Editors {
    city: Rc<EditBox>,
    folder: Rc<EditBox>,
}

struct SettingsWindow {
    state: StateDir,
    reload: String,
    startup: startup::Entry,
    form: RefCell<Form>,
    page: RefCell<Page>,
    palette: Cell<Palette>,
    painter: RefCell<Painter>,
    grid: Grid,
    attention: Cell<Attention>,
    visited: Cell<Visited>,
    /// Where the mouse is, if it is in the window.
    mouse: Cell<Option<(f32, f32)>>,
    held: Cell<Held>,
    scroll: Cell<Scroll>,
    places: Cell<Scroll>,
    editors: RefCell<Editors>,
    found: Background<Found>,
    dimmer: RefCell<Option<Dimmer>>,
    saved: Cell<bool>,
    /// Last, so that it closes after everything that uses it is gone.
    window: Window,
}

impl SettingsWindow {
    fn new(state: StateDir, reload: String) -> Result<Self> {
        let scale = display::scale();
        #[expect(clippy::cast_possible_truncation, reason = "a display scale, 1 to 5")]
        let grid = Grid(scale as f32);
        let startup = startup::Entry::new();
        let form = Form::new(
            load(&state),
            Surroundings {
                has_battery: machine::battery().is_some(),
                taskbar_problem: Helper::find().err(),
                starts_with_windows: startup.is_on(),
                default_folder: default_pictures()
                    .map(|folder| folder.display().to_string())
                    .unwrap_or_default(),
            },
        );
        let window = Window::framed(TITLE, placed(scale))?;
        let palette = colors(&window);
        let editors = Editors::new(&window, &palette, grid)?;
        editors.folder.set_text(&form.folder(shell::expand))?;
        let this = Self {
            state,
            reload,
            startup,
            form: RefCell::new(form),
            page: RefCell::default(),
            palette: Cell::new(palette),
            painter: RefCell::new(Painter::opaque(scale)?),
            grid,
            attention: Cell::default(),
            visited: Cell::default(),
            mouse: Cell::default(),
            held: Cell::new(Held::Nothing),
            scroll: Cell::default(),
            places: Cell::default(),
            editors: RefCell::new(editors),
            found: Background::new(&window),
            dimmer: RefCell::default(),
            saved: Cell::new(false),
            window,
        };
        this.refresh();
        Ok(this)
    }

    /// Each monitor has to answer over a slow link, so the window opens without
    /// waiting for them.
    fn find_displays(&self) {
        let report = self.found.reporter();
        match Dimmer::start(move |screens| report(Found::Screens(screens))) {
            Ok(dimmer) => {
                self.dimmer.replace(Some(dimmer));
            }
            Err(error) => {
                log::error("brightness", &error);
                self.form.borrow_mut().screens = Screens::Unreadable;
            }
        }
    }

    /// The window is no longer needed, but something may be left to do.
    fn finish(&self) {
        self.window.hide();
        let Some(dimmer) = self.dimmer.take() else { return };
        if !self.saved.get() {
            for (display, percent) in self.form.borrow().changed_screens() {
                dimmer.set(display, percent);
            }
        }
        dimmer.finish();
    }

    // ---- what is where --------------------------------------------------------------

    /// Puts everything in its place after something changed.
    fn refresh(&self) {
        self.arrange(self.window.inside());
        self.window.repaint(None);
    }

    fn arrange(&self, size: SIZE) {
        let inside = Area::from(RECT {
            right: size.cx,
            bottom: size.cy,
            ..RECT::default()
        })
        .divided(self.grid.0);
        // Nothing to be seen of a window in the taskbar.
        if inside.height < FOOTER_HEIGHT {
            return;
        }
        let page = {
            let painter = self.painter.borrow();
            let measure = |text: &str, style: page::Style, width: f32| {
                painter
                    .paragraph(text, style.font(), width)
                    .map_or((0.0, 1), |text| (text.width, text.lines))
            };
            page::arrange(
                &self.form.borrow(),
                (inside.width, inside.height),
                self.grid,
                &measure,
            )
        };
        let mut scroll = self.scroll.get();
        (scroll.view, scroll.extent) = (page.view.height, page.height);
        self.scroll.set(scroll.to(scroll.offset));
        if let Some(list) = page.area_of(Control::Places) {
            let mut places = self.places.get();
            places.view = paint::places_view(list, self.grid).height;
            places.extent =
                paint::place_row(list, Scroll::default(), self.form.borrow().places.len()).top - list.top;
            self.places.set(places.to(places.offset));
        }
        self.page.replace(page);
        self.place_editors();
    }

    /// The text boxes scroll along with the page.
    fn place_editors(&self) {
        let (page, editors) = (self.page.borrow(), self.editors.borrow());
        for (control, editor) in [(Control::City, &editors.city), (Control::Folder, &editors.folder)] {
            if let Some(input) = page.area_of(control) {
                let input = moved(input, -self.scroll.get().offset);
                editor.set_area(paint::text_area(input, control, self.grid));
            }
        }
    }

    /// Paints a control again, with the setting it belongs to.
    fn repaint(&self, control: Control) {
        if let Some(part) = self.part_of(control) {
            self.window.repaint(Some(part.pixels(self.grid.0)));
        }
    }

    /// All that may look different when something happens to a control.
    fn part_of(&self, control: Control) -> Option<Area> {
        const RING: f32 = 5.0;
        let page = self.page.borrow();
        let control = match control {
            Control::Place(_) => Control::Places,
            control => control,
        };
        let area = if Page::is_in_footer(control) {
            page.area_of(control)?
        } else {
            let has = |block: &&page::Block| block.parts.iter().any(|part| part.control == Some(control));
            let block = page.blocks.iter().find(has)?;
            moved(block.area, -self.scroll.get().offset)
        };
        Some(paint::outside(area, RING))
    }

    fn dip(&self, at: POINT) -> (f32, f32) {
        #[expect(clippy::cast_precision_loss, reason = "a place in a window")]
        let dip = |pixels: i32| pixels as f32 / self.grid.0;
        (dip(at.x), dip(at.y))
    }

    fn view_of_places(&self) -> Option<Area> {
        let list = self.page.borrow().area_of(Control::Places)?;
        Some(paint::places_view(
            moved(list, -self.scroll.get().offset),
            self.grid,
        ))
    }

    /// Where the thumb of a scroll bar moves, and how far it is.
    fn bar(&self, bar: Bar) -> Option<(Area, Scroll)> {
        let (area, scroll) = match bar {
            Bar::Page => (paint::page_bar(&self.page.borrow()), self.scroll.get()),
            Bar::Places => (paint::places_bar(self.view_of_places()?), self.places.get()),
        };
        scroll.is_needed().then_some((area, scroll))
    }

    /// The scroll bar at a place, if one is there.
    fn bar_at(&self, at: (f32, f32)) -> Option<Bar> {
        [Bar::Page, Bar::Places].into_iter().find(|bar| {
            let is_there = self.bar(*bar).is_some_and(|(area, _)| area.contains(at));
            is_there && self.page.borrow().view.contains(at)
        })
    }

    /// The control at a place, or the one of the places in the list.
    fn at(&self, at: (f32, f32)) -> Option<Control> {
        let control = self.page.borrow().at(at, self.scroll.get().offset)?;
        if control != Control::Places {
            return Some(control);
        }
        let view = self.view_of_places().filter(|view| view.contains(at))?;
        let rows = 0..self.form.borrow().places.len();
        let hit = rows
            .into_iter()
            .find(|index| paint::place_row(view, self.places.get(), *index).contains(at));
        Some(hit.map_or(Control::Places, Control::Place))
    }

    /// The thumb of a slider, as it is in the window.
    fn slider_thumb(&self, control: Control) -> Option<Area> {
        let scale = self.form.borrow().scale(control)?;
        let slider = self.page.borrow().area_of(control)?;
        let slider = moved(slider, -self.scroll.get().offset);
        Some(paint::slider_thumb(slider, scale.way(), self.grid))
    }

    // ---- scrolling --------------------------------------------------------------------

    fn scroll_to(&self, offset: f32) {
        let (old, new) = (self.scroll.get(), self.scroll.get().to(self.grid.snap(offset)));
        if old != new {
            self.scroll.set(new);
            self.place_editors();
            self.window.repaint(None);
            if self.held.get() == Held::Nothing {
                self.hover(self.mouse.get());
            }
        }
    }

    fn scroll_places_to(&self, offset: f32) {
        let new = self.places.get().to(self.grid.snap(offset));
        if self.places.replace(new) != new {
            self.repaint(Control::Places);
        }
    }

    fn scroll_bar_to(&self, bar: Bar, offset: f32) {
        match bar {
            Bar::Page => self.scroll_to(offset),
            Bar::Places => self.scroll_places_to(offset),
        }
    }

    /// Scrolls until a control can be seen, with some room around it.
    fn show(&self, control: Control) {
        const ROOM: f32 = 8.0;
        if Page::is_in_footer(control) {
            return;
        }
        let Some(area) = self.page.borrow().area_of(control) else {
            return;
        };
        let scroll = self
            .scroll
            .get()
            .show(area.top - ROOM, area.top + area.height + ROOM);
        self.scroll_to(scroll.offset);
    }

    // ---- the keyboard -----------------------------------------------------------------

    fn editor_of(&self, control: Option<Control>) -> Option<Rc<EditBox>> {
        let editors = self.editors.borrow();
        match control? {
            Control::City => Some(editors.city.clone()),
            Control::Folder => Some(editors.folder.clone()),
            _ => None,
        }
    }

    /// Gives a control the keyboard.
    fn focus(&self, control: Control, by_keyboard: bool) {
        let mut attention = self.attention.get();
        let before = attention.focused.replace(control);
        attention.shows_focus = by_keyboard;
        self.attention.set(attention);
        if before != Some(control) {
            if let Some(editor) = self.editor_of(before) {
                editor.set_focus(false);
            }
            if let Some(editor) = self.editor_of(Some(control)) {
                editor.set_focus(self.window.is_active());
            }
            let mut visited = self.visited.get();
            visited.visit(control);
            self.visited.set(visited);
        }
        if by_keyboard {
            self.show(control);
        }
        if let Some(before) = before {
            self.repaint(before);
        }
        self.repaint(control);
        if before != Some(control) {
            access::announce(&self.window, self.node_of(control), Change::Focused);
        }
    }

    /// True if the key was for the window, and not for the text in it.
    fn on_key(&self, key: Key) -> bool {
        let focused = self.attention.get().focused;
        let is_text = matches!(focused, Some(Control::City | Control::Folder));
        match key {
            Key::Tab { back } => {
                let to = {
                    let (page, form) = (self.page.borrow(), self.form.borrow());
                    movement::tab(&page, &form, &self.visited.get(), focused, back)
                };
                if let Some(to) = to {
                    self.focus(to, true);
                }
            }
            Key::Escape => self.press(Control::Cancel),
            Key::Enter { .. } => match focused {
                Some(Control::City) => self.press(Control::Search),
                Some(
                    button @ (Control::Search
                    | Control::Browse
                    | Control::OpenFolder
                    | Control::Credit
                    | Control::Cancel),
                ) => self.press(button),
                _ => self.press(Control::Save),
            },
            _ if is_text => return false,
            // It is used when the key is let go; until then it looks pressed.
            Key::Space => self.set_pressed(focused.filter(|control| *control != Control::Places)),
            Key::Plus | Key::Minus => {
                let is_on = focused
                    .filter(is_switch)
                    .and_then(|control| self.form.borrow().is_on(control));
                if let (Some(control), Some(is_on)) = (focused, is_on)
                    && is_on != (key == Key::Plus)
                {
                    self.press(control);
                }
            }
            _ => self.on_arrow(focused, key),
        }
        true
    }

    /// Moves what has the keyboard, or the keyboard, or the page.
    fn on_arrow(&self, focused: Option<Control>, key: Key) {
        let scale = focused.and_then(|control| self.form.borrow().scale(control));
        if let (Some(control), Some(scale)) = (focused, scale) {
            self.show_focus();
            let slide = match key {
                Key::Left | Key::Down => Slide::Step(-1),
                Key::Right | Key::Up => Slide::Step(1),
                Key::PageDown => Slide::Page(-1),
                Key::PageUp => Slide::Page(1),
                Key::Home => Slide::First,
                _ => Slide::Last,
            };
            return self.set_value(control, scale.after(slide));
        }
        if focused == Some(Control::Places) {
            let (selected, last) = {
                let form = self.form.borrow();
                (form.selected, form.places.len().saturating_sub(1))
            };
            let to = match key {
                Key::Up | Key::Left => selected.saturating_sub(1),
                Key::Down | Key::Right => (selected + 1).min(last),
                Key::Home | Key::PageUp => 0,
                _ => last,
            };
            self.show_focus();
            return self.press(Control::Place(to));
        }
        let direction = match key {
            Key::Up => Direction::Up,
            Key::Down => Direction::Down,
            Key::Left => Direction::Left,
            Key::Right => Direction::Right,
            Key::PageUp => return self.scroll_to(self.scroll.get().offset - self.scroll.get().view),
            Key::PageDown => return self.scroll_to(self.scroll.get().offset + self.scroll.get().view),
            _ => return,
        };
        self.move_focus(direction);
    }

    fn move_focus(&self, direction: Direction) {
        let line = match direction {
            Direction::Up => -LINE,
            Direction::Down => LINE,
            Direction::Left | Direction::Right => 0.0,
        };
        let focused = self.attention.get().focused;
        let is_in_footer = focused.is_some_and(Page::is_in_footer);
        let next = focused
            .filter(|from| is_in_footer || self.is_seen(*from))
            .and_then(|from| self.arrows(|arrows| arrows.next(from, direction)));
        // What cannot be seen comes into view line by line, and gets the keyboard
        // once it is there. The footer never does: the Tab key goes there.
        let is_seen = |to: &Control| is_in_footer || self.is_seen(*to);
        if !next.as_ref().is_some_and(is_seen) {
            self.scroll_to(self.scroll.get().offset + line);
        }
        if let Some(to) = next.filter(is_seen) {
            self.focus(to, true);
        }
    }

    fn is_seen(&self, control: Control) -> bool {
        self.arrows(|arrows| arrows.is_seen(control))
    }

    fn arrows<T>(&self, ask: impl FnOnce(&Arrows) -> T) -> T {
        ask(&Arrows {
            page: &self.page.borrow(),
            form: &self.form.borrow(),
            visited: self.visited.get(),
            offset: self.scroll.get().offset,
        })
    }

    fn show_focus(&self) {
        if let Some(focused) = self.attention.get().focused {
            self.focus(focused, true);
        }
    }

    fn set_pressed(&self, pressed: Option<Control>) {
        let mut attention = self.attention.get();
        let before = std::mem::replace(&mut attention.pressed, pressed);
        if before != pressed {
            self.attention.set(attention);
            [before, pressed]
                .into_iter()
                .flatten()
                .for_each(|control| self.repaint(control));
        }
    }

    // ---- the mouse --------------------------------------------------------------------

    fn on_press(&self, at: (f32, f32)) {
        if let Some(bar) = self.bar_at(at) {
            let Some((area, scroll)) = self.bar(bar) else {
                return;
            };
            let Some(thumb) = scroll.thumb(area) else { return };
            let is_on_thumb = (thumb.top..thumb.top + thumb.height).contains(&at.1);
            return self.hold(if is_on_thumb {
                Held::Bar(bar, at.1 - thumb.top)
            } else {
                Held::BesideBar(bar, at.1)
            });
        }
        let control = self.at(at);
        let Some(control) = control.filter(|control| self.form.borrow().is_enabled(*control)) else {
            return;
        };
        match control {
            Control::Place(_) => {
                self.focus(Control::Places, false);
                self.press(control);
            }
            Control::Places => self.focus(control, false),
            Control::Opacity | Control::Brightness(_) => {
                self.focus(control, false);
                let Some(thumb) = self.slider_thumb(control) else {
                    return;
                };
                if (thumb.left..thumb.left + thumb.width).contains(&at.0) {
                    self.set_pressed(Some(control));
                    self.hold(Held::Slider(control, at.0 - thumb.left));
                } else {
                    self.hold(Held::BesideSlider(control, at.0));
                }
            }
            _ => {
                self.focus(control, false);
                self.set_pressed(Some(control));
                self.hold(Held::Control(control));
            }
        }
    }

    fn hold(&self, held: Held) {
        self.window.capture_mouse();
        self.held.set(held);
        if self.page_towards(held) {
            self.window.start_timer(REPEAT, FIRST_REPEAT_MS);
        }
    }

    /// Moves a slider or a scroll bar towards the mouse. False if it is there, or
    /// something else is being held.
    fn page_towards(&self, held: Held) -> bool {
        let side = |from: f32, length: f32, at: f32| {
            if at < from {
                -1
            } else {
                i32::from(at >= from + length)
            }
        };
        match held {
            Held::BesideSlider(control, x) => {
                let scale = self.form.borrow().scale(control);
                let (Some(thumb), Some(scale)) = (self.slider_thumb(control), scale) else {
                    return false;
                };
                let pages = side(thumb.left, thumb.width, x);
                self.set_value(control, scale.after(Slide::Page(pages)));
                pages != 0
            }
            Held::BesideBar(bar, y) => {
                let Some((area, scroll)) = self.bar(bar) else {
                    return false;
                };
                let Some(thumb) = scroll.thumb(area) else {
                    return false;
                };
                let pages = side(thumb.top, thumb.height, y);
                #[expect(clippy::cast_precision_loss, reason = "one, or none")]
                let by = pages as f32 * scroll.view;
                self.scroll_bar_to(bar, scroll.offset + by);
                pages != 0
            }
            _ => false,
        }
    }

    fn on_drag(&self, at: (f32, f32)) {
        match self.held.get() {
            Held::Control(control) => {
                self.set_pressed(Some(control).filter(|control| self.at(at) == Some(*control)));
            }
            Held::Slider(control, from) => {
                let (Some(slider), Some(thumb)) =
                    (self.page.borrow().area_of(control), self.slider_thumb(control))
                else {
                    return;
                };
                let Some(scale) = self.form.borrow().scale(control) else {
                    return;
                };
                let way = (at.0 - from - slider.left) / (slider.width - thumb.width);
                let range = f64::from(scale.max - scale.min);
                let value = scale.snap(f64::from(scale.min) + f64::from(way) * range);
                self.set_value(control, value);
            }
            Held::Bar(bar, from) => {
                if let Some((area, scroll)) = self.bar(bar) {
                    self.scroll_bar_to(bar, scroll.with_thumb_at(area, at.1 - from).offset);
                }
            }
            // Where it goes to, if the mouse moves while it does.
            Held::BesideSlider(control, _) => self.held.set(Held::BesideSlider(control, at.0)),
            Held::BesideBar(bar, _) => self.held.set(Held::BesideBar(bar, at.1)),
            Held::Nothing | Held::Text(_) => {}
        }
    }

    fn let_go(&self) -> Held {
        self.window.stop_timer(REPEAT);
        self.set_pressed(None);
        self.held.replace(Held::Nothing)
    }

    /// Finds out what the mouse is over, which also changes when the page moves
    /// under it.
    fn hover(&self, at: Option<(f32, f32)>) {
        self.mouse.set(at);
        let is_on =
            |thumb: Option<Area>| matches!((thumb, at), (Some(thumb), Some(at)) if thumb.contains(at));
        let bar = at.and_then(|at| self.bar_at(at));
        let hovered = if let Some(bar) = bar {
            let thumb = self.bar(bar).and_then(|(area, scroll)| scroll.thumb(area));
            is_on(thumb).then_some(match bar {
                Bar::Page => Hovered::PageThumb,
                Bar::Places => Hovered::PlacesThumb,
            })
        } else {
            at.and_then(|at| self.at(at)).map(|control| {
                if is_on(self.slider_thumb(control)) {
                    Hovered::SliderThumb(control)
                } else {
                    Hovered::Control(control)
                }
            })
        };
        let mut attention = self.attention.get();
        let before = std::mem::replace(&mut attention.hovered, hovered);
        if before == hovered {
            return;
        }
        self.attention.set(attention);
        for hovered in [before, hovered].into_iter().flatten() {
            match hovered {
                Hovered::Control(control) | Hovered::SliderThumb(control) => self.repaint(control),
                Hovered::PlacesThumb => self.repaint(Control::Places),
                Hovered::PageThumb => {
                    let bar = paint::page_bar(&self.page.borrow());
                    self.window.repaint(Some(bar.pixels(self.grid.0)));
                }
            }
        }
    }

    fn on_wheel(&self, notches: f64, at: POINT) {
        #[expect(clippy::cast_possible_truncation, reason = "a few notches")]
        let notches = notches as f32;
        let at = self.dip(at);
        let places = self.places.get();
        if places.is_needed() && self.view_of_places().is_some_and(|view| view.contains(at)) {
            self.scroll_places_to(places.offset - notches * 3.0 * page::PLACE_HEIGHT);
        } else {
            self.scroll_to(self.scroll.get().offset - notches * NOTCH);
        }
        self.hover(Some(at));
    }

    // ---- using it ---------------------------------------------------------------------

    /// Uses a control, whoever asks for it.
    fn press(&self, control: Control) {
        let is_on = |control| self.form.borrow().is_on(control);
        let before = is_on(control);
        let deed = self.form.borrow_mut().press(control);
        if let Control::Place(index) = control {
            let mut places = self.places.get();
            let row = paint::place_row(Area::new(0.0, 0.0, 0.0, 0.0), Scroll::default(), index);
            places = places.show(row.top, row.top + row.height);
            self.scroll_places_to(places.offset);
        }
        if before != is_on(control) {
            self.refresh();
            let change = if is_switch(&control) {
                Change::Switched(before == Some(false))
            } else {
                Change::Selected
            };
            access::announce(&self.window, self.node_of(control), change);
        }
        match deed {
            Some(Deed::Search) => self.search(),
            Some(Deed::Browse) => self.browse(),
            Some(Deed::OpenFolder) => report(shell::open_folder(&self.state.path)),
            Some(Deed::OpenCredit) => report(shell::open_url(weather::CREDIT_URL)),
            Some(Deed::Save) => self.save(),
            Some(Deed::Close) => window::quit(),
            None => {}
        }
    }

    fn set_value(&self, control: Control, value: i32) {
        let from = self.form.borrow().scale(control).map(|scale| scale.value);
        if !self.form.borrow_mut().set(control, value) {
            return;
        }
        if let (Control::Brightness(display), Some(dimmer)) = (control, &*self.dimmer.borrow()) {
            dimmer.set(display, value);
        }
        self.refresh();
        if let Some(from) = from {
            let change = Change::Value {
                from: from.into(),
                to: value.into(),
            };
            access::announce(&self.window, self.node_of(control), change);
        }
    }

    fn text_of(&self, control: Control) -> String {
        self.editor_of(Some(control))
            .and_then(|editor| editor.text().ok())
            .unwrap_or_default()
    }

    fn search(&self) {
        let city = self.text_of(Control::City);
        let query = self.form.borrow_mut().start_search(&city);
        self.refresh();
        access::announce(&self.window, access::WINDOW, Change::Contents);
        let Some(query) = query else { return };
        let path = weather::search_path(&query, &Culture::display_language());
        self.found.run(move || {
            let answer = nilam_net::Request {
                host: weather::SEARCH_HOST,
                port: 443,
                secure: true,
                path: &path,
                user_agent: crate::USER_AGENT,
            }
            .text();
            let places =
                answer.and_then(|text| weather::parse_search(&text).map_err(|error| error.to_string()));
            let places =
                places.map_err(|error| log::warn("settings", &format!("city search failed: {error}")));
            Found::Places(query, places.ok())
        });
    }

    fn browse(&self) {
        let start = self.text_of(Control::Folder);
        match shell::pick_folder(
            &self.window,
            "Choose a folder of pictures",
            Path::new(start.trim()),
        ) {
            Ok(Some(folder)) => {
                if let Some(editor) = self.editor_of(Some(Control::Folder)) {
                    report(editor.set_text(&folder.display().to_string()));
                }
                self.repaint(Control::Folder);
            }
            Ok(None) => {}
            // The text box still works.
            Err(error) => log::warn("settings", &format!("the folder picker failed: {error}")),
        }
    }

    fn save(&self) {
        let settings = self.form.borrow().finish(&self.text_of(Control::Folder));
        if let Some(on) = self.form.borrow().new_startup() {
            let set = std::env::current_exe().and_then(|program| self.startup.set(on, &program));
            if let Err(error) = set {
                log::error("startup", &error);
            }
        }
        if let Err(error) = file::save(&self.state, &settings) {
            log::error("settings", &error);
        }
        // If no widgets are running, they will read the file when they start.
        Event::set_existing(&self.reload);
        self.saved.set(true);
        window::quit();
    }

    /// Catches up with a text box after it was given something to do.
    fn follow(&self, control: Control) {
        if self
            .editor_of(Some(control))
            .is_some_and(|editor| editor.take_needs_paint())
        {
            self.repaint(control);
        }
    }

    /// Follows a contrast theme, or light and dark, while the window is open.
    fn follow_colors(&self) {
        let palette = colors(&self.window);
        if self.palette.replace(palette) == palette {
            return;
        }
        let texts = [Control::City, Control::Folder].map(|control| self.text_of(control));
        let editors = match Editors::new(&self.window, &palette, self.grid) {
            Ok(editors) => editors,
            Err(error) => return log::error("settings", &error),
        };
        for (editor, text) in [&editors.city, &editors.folder].into_iter().zip(texts) {
            report(editor.set_text(&text));
        }
        let old = self.editors.replace(editors);
        drop(old);
        if let Some(editor) = self.editor_of(self.attention.get().focused) {
            editor.set_focus(self.window.is_active());
        }
        self.refresh();
    }

    /// Everything there is to paint, and what to paint it with.
    fn with_scene<T>(&self, paint: impl FnOnce(&mut Painter, &Scene) -> T) -> T {
        let editors = self.editors.borrow();
        let scene = Scene {
            form: &self.form.borrow(),
            page: &self.page.borrow(),
            palette: self.palette.get(),
            grid: self.grid,
            attention: self.attention.get(),
            scroll: self.scroll.get(),
            places: self.places.get(),
            city: &editors.city,
            folder: &editors.folder,
        };
        paint(&mut self.painter.borrow_mut(), &scene)
    }

    // ---- for screen readers -------------------------------------------------------------

    fn node_of(&self, control: Control) -> u32 {
        match control {
            // The keyboard is on the place, for those who ask.
            Control::Places => node::of(Control::Place(self.form.borrow().selected)),
            control => node::of(control),
        }
    }

    fn nodes(&self, form: &Form, page: &Page) -> Vec<Node> {
        let (scroll, attention) = (self.scroll.get(), self.attention.get());
        let mut texts = node::TEXTS..;
        let mut nodes = Vec::new();
        for (part, area, is_enabled) in page.parts(scroll.offset) {
            let is_footer = part.control.is_some_and(Page::is_in_footer);
            let is_shown = is_footer || area.top < page.view.height && area.top + area.height > 0.0;
            let pixels = area.pixels(self.grid.0);
            let kind = match (&part.look, part.control) {
                (Look::Text(text, _) | Look::Line(text, _), _) => {
                    let mut node = Node::new(texts.next().unwrap_or(node::TEXTS), Kind::Text, text, pixels);
                    node.is_shown = is_shown;
                    nodes.push(node);
                    continue;
                }
                (Look::Card, Some(control)) => Kind::Switch(form.is_on(control) == Some(true)),
                (Look::Choice(_), Some(control)) => Kind::Choice(form.is_on(control) == Some(true)),
                (Look::Button { .. } | Look::Bare(_), _) => Kind::Button,
                (Look::Link(..), _) => Kind::Link,
                (Look::Input(_), control) => match self.editor_of(control) {
                    Some(editor) => Kind::Edit(editor),
                    None => continue,
                },
                (Look::Slider, Some(control)) => match form.scale(control) {
                    Some(scale) => Kind::Slider(Range {
                        value: scale.value.into(),
                        min: scale.min.into(),
                        max: scale.max.into(),
                        small_step: scale.step.into(),
                        large_step: scale.page.into(),
                    }),
                    None => continue,
                },
                (Look::Places, _) => Kind::List,
                _ => continue,
            };
            let Some(control) = part.control else { continue };
            let mut node = Node::new(node::of(control), kind, name_of(form, control), pixels);
            node.is_enabled = is_enabled && form.is_enabled(control);
            node.can_focus = control != Control::Places && node.is_enabled;
            node.is_focused = node.can_focus && attention.focused == Some(control) && self.window.is_active();
            node.is_shown = is_shown;
            nodes.push(node);
            if control == Control::Places {
                nodes.extend(self.place_nodes(form, paint::places_view(area, self.grid), page.view));
            }
        }
        nodes
    }

    fn place_nodes(&self, form: &Form, view: Area, page_view: Area) -> Vec<Node> {
        let is_focused = self.attention.get().focused == Some(Control::Places) && self.window.is_active();
        let place = |(index, place): (usize, &GeoPlace)| {
            let row = paint::place_row(view, self.places.get(), index);
            let is_selected = form.selected == index;
            let id = node::of(Control::Place(index));
            let mut node = Node::new(
                id,
                Kind::Item(is_selected),
                place.label(),
                row.pixels(self.grid.0),
            );
            node.parent = node::of(Control::Places);
            node.can_focus = true;
            node.is_focused = is_focused && is_selected;
            let middle = (row.left + 1.0, row.top + row.height / 2.0);
            node.is_shown = view.contains(middle) && page_view.contains(middle);
            node
        };
        form.places.iter().enumerate().map(place).collect()
    }
}

/// The numbers controls are known by to other programs.
mod node {
    use super::{CLOCKS, CardId, Control, UNITS};

    const PLACES: u32 = 1000;
    const DISPLAYS: u32 = 2000;
    pub const TEXTS: u32 = 3000;
    const CARDS: u32 = 1;
    const FIRST_UNIT: u32 = 10;
    const FIRST_CLOCK: u32 = 13;
    const OTHERS: [Control; 14] = [
        Control::City,
        Control::Search,
        Control::Places,
        Control::IdlePhotos,
        Control::Browse,
        Control::Folder,
        Control::ClearTaskbar,
        Control::Launcher,
        Control::Opacity,
        Control::Startup,
        Control::OpenFolder,
        Control::Credit,
        Control::Save,
        Control::Cancel,
    ];
    const FIRST_OTHER: u32 = 20;

    fn position<T: PartialEq>(all: &[T], this: &T) -> u32 {
        let index = all.iter().position(|one| one == this).unwrap_or_default();
        u32::try_from(index).unwrap_or_default()
    }

    pub fn of(control: Control) -> u32 {
        match control {
            Control::Card(card) => CARDS + position(&CardId::ALL, &card),
            Control::Unit(unit) => FIRST_UNIT + position(&UNITS.map(|(unit, ..)| unit), &unit),
            Control::Clock(clock) => FIRST_CLOCK + position(&CLOCKS.map(|(clock, ..)| clock), &clock),
            Control::Place(index) => PLACES + u32::try_from(index).unwrap_or_default(),
            Control::Brightness(index) => DISPLAYS + u32::try_from(index).unwrap_or_default(),
            other => FIRST_OTHER + position(&OTHERS, &other),
        }
    }

    pub fn control(id: u32) -> Option<Control> {
        let at = |first: u32| id.checked_sub(first).map(|index| index as usize);
        if let Some(index) = at(DISPLAYS) {
            return (id < TEXTS).then_some(Control::Brightness(index));
        }
        if let Some(index) = at(PLACES) {
            return Some(Control::Place(index));
        }
        if let Some(index) = at(FIRST_OTHER) {
            return OTHERS.get(index).copied();
        }
        if let Some(index) = at(FIRST_CLOCK) {
            return CLOCKS.get(index).map(|(clock, ..)| Control::Clock(*clock));
        }
        if let Some(index) = at(FIRST_UNIT) {
            return UNITS.get(index).map(|(unit, ..)| Control::Unit(*unit));
        }
        CardId::ALL.get(at(CARDS)?).copied().map(Control::Card)
    }
}

/// What a screen reader says for a control.
fn name_of(form: &Form, control: Control) -> String {
    let name = match control {
        Control::Card(CardId::DayBanner) => "Day banner",
        Control::Card(card) => return format!("{} card", card.name()),
        Control::City => "City to search for",
        Control::Search => "Search",
        Control::Places | Control::Place(_) => "Matching places",
        Control::Unit(unit) => UNITS
            .iter()
            .find(|(this, ..)| *this == unit)
            .map_or("", |(_, _, name)| name),
        Control::Clock(clock) => CLOCKS
            .iter()
            .find(|(this, ..)| *this == clock)
            .map_or("", |(_, _, name)| name),
        Control::IdlePhotos => "Show pictures while nothing is playing",
        Control::Browse => "Browse",
        Control::Folder => "Picture folder",
        Control::Brightness(index) => {
            let name = form.screen(index).map_or("", |screen| &screen.name);
            return format!("Brightness of {name}");
        }
        Control::ClearTaskbar => "Clear taskbar on the desktop",
        Control::Launcher => "Search apps with Alt+Space",
        Control::Opacity => "Card opacity",
        Control::Startup => "Start with Windows",
        Control::OpenFolder => "Open settings folder",
        Control::Credit => "Weather data by Open-Meteo.com",
        Control::Save => "Save",
        Control::Cancel => "Cancel",
    };
    name.to_owned()
}

fn is_switch(control: &Control) -> bool {
    matches!(
        control,
        Control::Card(_) | Control::IdlePhotos | Control::ClearTaskbar | Control::Launcher | Control::Startup
    )
}

/// Nothing depends on these, so a failure is only written down.
fn report(result: Result<()>) {
    if let Err(error) = result {
        log::error("settings", &error);
    }
}

impl Editors {
    fn new(window: &Window, palette: &Palette, grid: Grid) -> Result<Self> {
        /// A search needs no more, and a path cannot have more.
        const LONGEST: u16 = 32_000;
        let style = Style {
            size: 14.0,
            lines: Lines::One(LONGEST),
            text: bgr(palette.text),
            selection: bgr(mixed(palette.accent, palette.input_focus, 0.4)),
            caret: Color::argb(palette.text),
        };
        // `place_editors` knows better where they are.
        let area = Area::new(0.0, 0.0, 100.0, 20.0);
        let editor = || EditBox::new(window, area, style, grid.0).map(Rc::new);
        Ok(Self {
            city: editor()?,
            folder: editor()?,
        })
    }
}

/// The user's colours, which the title bar gets as well.
fn colors(window: &Window) -> Palette {
    const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
    const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
    if display::high_contrast() {
        return display::contrast_theme().into();
    }
    let is_dark = registry::read_number(PERSONALIZE, "AppsUseLightTheme") == Some(0);
    let accent = registry::read(ACCENT, "AccentPalette").and_then(|shades| shade(&shades, is_dark));
    let palette = Palette::new(is_dark, accent);
    window.color_title_bar(is_dark, bgr(palette.background));
    palette
}

/// From `0xAARRGGBB` to `0xBBGGRR`, as GDI has it.
const fn bgr(argb: u32) -> u32 {
    argb.swap_bytes() >> 8
}

/// So much of one colour on another.
fn mixed(over: u32, under: u32, share: f64) -> u32 {
    let [over, under] = [over, under].map(u32::to_be_bytes);
    let mut mixed = [0xff; 4];
    for ((to, over), under) in mixed.iter_mut().zip(over).zip(under).skip(1) {
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "0 to 255")]
        let value = (f64::from(over) * share + f64::from(under) * (1.0 - share)).round() as u8;
        *to = value;
    }
    u32::from_be_bytes(mixed)
}

/// In the middle of the screen the mouse is on. Tall enough for most of the page,
/// and never taller than the screen.
fn placed(scale: f64) -> RECT {
    const ROOM: f64 = 48.0;
    let screen = display::work_area_under_mouse();
    let height = HEIGHT.min(screen.height - ROOM).max(MIN_HEIGHT);
    #[expect(clippy::cast_possible_truncation, reason = "a place on the screen")]
    let pixels = |dip: f64| (dip * scale).round() as i32;
    let left = pixels(screen.left + (screen.width - WIDTH) / 2.0);
    let top = pixels(screen.top + (screen.height - height) / 2.0);
    RECT {
        left,
        top,
        right: left + pixels(WIDTH),
        bottom: top + pixels(height),
    }
}

impl Handler for SettingsWindow {
    fn on_input(&self, input: &Input) -> bool {
        let focused = self.attention.get().focused;
        if input.is_about_text() {
            self.follow(Control::City);
            self.follow(Control::Folder);
            return true;
        }
        if let Some((notches, at)) = input.wheel() {
            self.on_wheel(notches, at);
            return true;
        }
        if let Some(pointer) = input.pointer() {
            let pressed = match pointer {
                Pointer::Press(at) => {
                    let at = self.dip(at);
                    let control = self.at(at).filter(|_| self.bar_at(at).is_none());
                    let control = control.filter(|control| self.form.borrow().is_enabled(*control));
                    control.filter(|control| matches!(control, Control::City | Control::Folder))
                }
                _ => None,
            };
            if let Some(control) = pressed {
                self.focus(control, false);
                self.held.set(Held::Text(control));
            }
            let Held::Text(control) = self.held.get() else {
                return false;
            };
            if let Some(editor) = self.editor_of(Some(control)) {
                editor.input(&input.within(editor.bounds()));
                self.follow(control);
            }
            if let Pointer::Release(_) = pointer {
                self.held.set(Held::Nothing);
            }
            return true;
        }
        if let Some(has_focus) = input.focus() {
            if let Some(editor) = self.editor_of(focused) {
                editor.set_focus(has_focus);
            }
            if !has_focus {
                self.set_pressed(None);
            }
            if let Some(focused) = focused {
                self.repaint(focused);
            }
            return false;
        }
        if input.key().is_some_and(|key| self.on_key(key)) {
            return true;
        }
        if input.released_key() == Some(Key::Space)
            && let Some(control) = self.attention.get().pressed
        {
            self.set_pressed(None);
            self.press(control);
            return true;
        }
        let (Some(control), Some(editor)) = (focused, self.editor_of(focused)) else {
            return false;
        };
        let taken = editor.input(input);
        self.follow(control);
        taken
    }

    fn on_timer(&self, _: HWND, id: usize) {
        if id == REPEAT {
            self.window.start_timer(REPEAT, NEXT_REPEAT_MS);
            self.page_towards(self.held.get());
        }
    }

    fn on_pointer(&self, _: HWND, pointer: Pointer<POINT>) {
        match pointer.map(|at| self.dip(at)) {
            Pointer::Press(at) => self.on_press(at),
            Pointer::Move(at) => {
                // What is held stays what the mouse is on.
                if self.held.get() == Held::Nothing {
                    self.hover(Some(at));
                } else {
                    self.on_drag(at);
                }
            }
            Pointer::Release(at) => {
                let held = self.let_go();
                Window::release_mouse();
                if let Held::Control(control) = held
                    && self.at(at) == Some(control)
                {
                    self.press(control);
                }
                self.hover(Some(at));
            }
            Pointer::Leave => self.hover(None),
            Pointer::Lost => {
                self.let_go();
            }
        }
    }

    fn cursor(&self, _: HWND, at: POINT) -> Cursor {
        let at = self.dip(at);
        let control = self
            .at(at)
            .filter(|control| self.form.borrow().is_enabled(*control));
        match control.filter(|_| self.bar_at(at).is_none()) {
            Some(Control::City | Control::Folder) => Cursor::Text,
            Some(Control::OpenFolder | Control::Credit) => Cursor::Hand,
            _ => Cursor::Arrow,
        }
    }

    fn on_menu(&self, _: HWND, at: Option<POINT>) {
        let control = match at {
            Some(at) => self.at(self.dip(at)),
            None => self.attention.get().focused,
        };
        let control = control.filter(|control| self.form.borrow().is_enabled(*control));
        if let (Some(control), Some(editor)) = (control, self.editor_of(control)) {
            self.focus(control, at.is_none());
            edit_menu::show(&self.window, &self.window, &editor);
            self.follow(control);
        }
    }

    fn on_wake_up(&self, _: HWND) {
        while let Some(found) = self.found.next() {
            match found {
                Found::Screens(screens) => self.form.borrow_mut().screens = Screens::Found(screens),
                Found::Places(city, places) => {
                    self.places.set(Scroll::default());
                    self.form.borrow_mut().end_search(&city, places);
                }
            }
            self.refresh();
            access::announce(&self.window, access::WINDOW, Change::Contents);
        }
    }

    fn on_close(&self, _: HWND) {
        window::quit();
    }

    fn on_paint(&self, _: HWND, request: &PaintRequest) {
        let size = self.window.inside();
        let painted = self
            .with_scene(|painter, scene| painter.paint_opaque(size, request, |canvas| scene.paint(canvas)));
        report(painted);
    }

    fn on_resized(&self, _: HWND) {
        self.refresh();
    }

    fn smallest(&self, _: HWND) -> Option<SIZE> {
        #[expect(clippy::cast_possible_truncation, reason = "the size of a window")]
        let pixels = |dip: f64| (dip * f64::from(self.grid.0)).round() as i32;
        Some(SIZE {
            cx: pixels(MIN_WIDTH),
            cy: pixels(MIN_HEIGHT),
        })
    }

    fn on_news(&self, _: HWND, news: News) {
        if news == News::Environment {
            self.follow_colors();
        }
    }

    fn contents(&self, _: HWND) -> Vec<Node> {
        // Whoever asks may do so while something is being changed.
        match (self.form.try_borrow(), self.page.try_borrow()) {
            (Ok(form), Ok(page)) => self.nodes(&form, &page),
            _ => Vec::new(),
        }
    }

    fn on_request(&self, _: HWND, node: u32, request: Request) {
        let Some(control) = node::control(node) else {
            return;
        };
        match request {
            Request::Focus => {
                let control = if let Control::Place(_) = control {
                    Control::Places
                } else {
                    control
                };
                self.focus(control, true);
            }
            Request::Press => self.press(control),
            Request::SetValue(value) => {
                let scale = self.form.borrow().scale(control);
                if let Some(scale) = scale {
                    self.set_value(control, scale.snap(value));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use nilam_core::settings::Settings;

    use super::form::tests::place;
    use super::*;
    use crate::platform::background::Com;

    /// The window on a profile that is not there, with two displays that are not
    /// there either. It is never shown.
    fn window() -> (Com, SettingsWindow) {
        let com = Com::start().unwrap();
        let state = StateDir {
            path: std::env::temp_dir().join("nilam-no-such-profile"),
            overridden: true,
        };
        let this = SettingsWindow::new(state, String::new()).unwrap();
        let screen = |percent| Screen::new("Display".to_owned(), String::new(), percent);
        this.form.borrow_mut().screens = Screens::Found(vec![screen(Some(35)), screen(None)]);
        this.refresh();
        (com, this)
    }

    fn found(this: &SettingsWindow) {
        let places = (0..6).map(|index| place(&format!("Place {index}"), "Nowhere"));
        this.form.borrow_mut().start_search("Place");
        this.form.borrow_mut().end_search("Place", Some(places.collect()));
        this.refresh();
    }

    /// All of the page at once, as if a screen were that tall, for the README's
    /// picture. `tools/make-readme-images.ps1` puts a frame around it.
    #[test]
    fn readme_settings() {
        const SCALE: f32 = 1.5;
        const WIDTH: i32 = 1020;
        let (_com, mut this) = window();
        let mut settings = Settings::default();
        settings.launcher = true;
        settings.clear_taskbar = true;
        settings.photo_folder = r"C:\Users\you\Pictures\wallpaper".to_owned();
        let around = Surroundings {
            has_battery: true,
            taskbar_problem: None,
            starts_with_windows: true,
            default_folder: String::new(),
        };
        let mut form = Form::new(settings, around);
        let screen = Screen::new(
            "Built-in display".to_owned(),
            "Laptop screen".to_owned(),
            Some(60),
        );
        form.screens = Screens::Found(vec![screen]);
        form.start_search("Kozhikode");
        let kozhikode = GeoPlace {
            region: Some("Kerala".to_owned()),
            ..place("Kozhikode", "India")
        };
        form.end_search("Kozhikode", Some(vec![kozhikode]));

        // Windows' own accent colour, not the one chosen here.
        let palette = Palette::new(true, None);
        this.grid = Grid(SCALE);
        this.painter.replace(Painter::opaque(f64::from(SCALE)).unwrap());
        this.palette.set(palette);
        let editors = Editors::new(&this.window, &palette, this.grid).unwrap();
        editors.city.set_text("Kozhikode").unwrap();
        editors.folder.set_text(&form.folder(str::to_owned)).unwrap();
        this.editors.replace(editors);
        this.form.replace(form);

        this.arrange(SIZE { cx: WIDTH, cy: 9000 });
        #[expect(clippy::cast_possible_truncation, reason = "a few thousand pixels")]
        let cy = ((this.page.borrow().height + FOOTER_HEIGHT) * SCALE).ceil() as i32 + 1;
        let size = SIZE { cx: WIDTH, cy };
        this.arrange(size);
        assert!(!this.page.borrow().has_scroll_bar);
        let pixels =
            this.with_scene(|painter, scene| painter.sample(size, None, |canvas| scene.paint(canvas)));
        if let Some(folder) = std::env::var_os("NILAM_SAMPLES") {
            let file = Path::new(&folder).join(format!("readme-Settings-{WIDTH}x{cy}.bgra"));
            std::fs::write(file, pixels.unwrap()).unwrap();
        }
    }

    #[test]
    fn painting_a_part_is_enough() {
        let (_com, this) = window();
        found(&this);
        let size = this.window.inside();
        let all =
            || this.with_scene(|painter, scene| painter.sample(size, None, |canvas| scene.paint(canvas)));
        let controls = [
            Control::Card(CardId::Clock),
            Control::Card(CardId::Notes),
            Control::City,
            Control::Search,
            Control::Place(2),
            Control::Unit(UNITS[1].0),
            Control::Browse,
            Control::Brightness(0),
            Control::OpenFolder,
            Control::Save,
            Control::Cancel,
        ];
        for control in controls {
            this.attention.set(Attention::default());
            if !Page::is_in_footer(control) {
                let shown = if let Control::Place(_) = control {
                    Control::Places
                } else {
                    control
                };
                this.show(shown);
            }
            let focused = if let Control::Place(_) = control {
                Control::Places
            } else {
                control
            };
            for attention in [
                Attention {
                    hovered: Some(Hovered::Control(control)),
                    ..Attention::default()
                },
                Attention {
                    hovered: Some(Hovered::SliderThumb(control)),
                    pressed: Some(control),
                    ..Attention::default()
                },
                Attention {
                    focused: Some(focused),
                    shows_focus: true,
                    ..Attention::default()
                },
            ] {
                this.attention.set(Attention::default());
                let before = all().unwrap();
                this.attention.set(attention);
                let part = this.part_of(control).unwrap();
                let after = this.with_scene(|painter, scene| {
                    // Windows asks for whole pixels.
                    let part = Area::from(part.pixels(scene.grid.0)).divided(scene.grid.0);
                    painter.sample_part(size, part, |canvas| scene.paint(canvas))
                });
                let after = after.unwrap();
                assert!(after == all().unwrap(), "{control:?} {attention:?}");
                // Only the thumb of a slider answers to the mouse.
                let is_track = attention.hovered == Some(Hovered::Control(Control::Brightness(0)));
                assert!(is_track || after != before, "{control:?} {attention:?}");
            }
        }
    }

    #[test]
    fn keys_do_what_they_say() {
        let (_com, this) = window();
        let focused = || this.attention.get().focused;
        let tab = Key::Tab { back: false };
        assert!(this.on_key(tab));
        assert_eq!(focused(), Some(Control::Card(CardId::Clock)));
        let is_on = |control| this.form.borrow().is_on(control) == Some(true);
        assert!(is_on(Control::Card(CardId::Clock)));
        this.on_key(Key::Minus);
        this.on_key(Key::Minus);
        assert!(!is_on(Control::Card(CardId::Clock)));
        this.on_key(Key::Plus);
        assert!(is_on(Control::Card(CardId::Clock)));

        // It takes as many keys as there are lines until the next one is in sight.
        this.focus(Control::City, true);
        assert!(
            !this.on_key(Key::Left) && !this.on_key(Key::Space),
            "the text has them"
        );
        this.focus(Control::Startup, true);
        for _ in 0..100 {
            this.on_key(Key::Down);
        }
        assert_eq!(focused(), Some(Control::OpenFolder));
        let scroll = this.scroll.get();
        assert_eq!(scroll, scroll.to(f32::MAX));

        this.focus(Control::Opacity, true);
        this.on_key(Key::Up);
        this.on_key(Key::PageUp);
        assert_eq!(this.form.borrow().scale(Control::Opacity).unwrap().value, 95);

        found(&this);
        this.focus(Control::Places, true);
        for _ in 0..4 {
            this.on_key(Key::Down);
        }
        assert_eq!(this.form.borrow().selected, 4);
        assert!(this.places.get().offset > 0.0, "it is in sight");
        this.on_key(Key::Home);
        assert_eq!((this.form.borrow().selected, this.places.get().offset), (0, 0.0));
    }

    #[test]
    fn a_held_mouse_goes_on() {
        let (_com, this) = window();
        let middle = |area: Area| (area.left + area.width / 2.0, area.top + area.height / 2.0);
        this.show(Control::Opacity);
        let value = || this.form.borrow().scale(Control::Opacity).unwrap().value;
        let slider = this.page.borrow().area_of(Control::Opacity).unwrap();
        let slider = moved(slider, -this.scroll.get().offset);
        let thumb = middle(this.slider_thumb(Control::Opacity).unwrap());

        // Dragged as far as it goes, and beyond.
        this.on_press(thumb);
        this.on_drag((thumb.0 - 1000.0, thumb.1));
        assert_eq!(value(), 40);
        this.on_drag((slider.left + slider.width, 0.0));
        assert_eq!(value(), 100);
        this.let_go();
        // Page by page to where the mouse is, and no farther.
        this.on_press((slider.left + slider.width / 2.0, thumb.1));
        assert_eq!(value(), 90);
        while this.page_towards(this.held.get()) {}
        assert_eq!(value(), 70);
        this.let_go();

        let (bar, scroll) = this.bar(Bar::Page).unwrap();
        let thumb = scroll.thumb(bar).unwrap();
        this.on_press((bar.left + 5.0, thumb.top + 1.0));
        this.on_drag((0.0, -500.0));
        assert_eq!(this.scroll.get().offset, 0.0);
        this.let_go();
        // Let go elsewhere, a button does nothing.
        this.on_press(middle(
            this.page.borrow().area_of(Control::Card(CardId::Clock)).unwrap(),
        ));
        assert_eq!(this.attention.get().pressed, Some(Control::Card(CardId::Clock)));
        this.on_drag((0.0, 0.0));
        assert_eq!(this.attention.get().pressed, None);
        this.let_go();
        Window::release_mouse();
    }

    #[test]
    fn every_control_has_a_number_of_its_own() {
        let mut all: Vec<Control> = CardId::ALL.map(Control::Card).to_vec();
        all.extend(UNITS.map(|(unit, ..)| Control::Unit(unit)));
        all.extend(CLOCKS.map(|(clock, ..)| Control::Clock(clock)));
        all.extend([Control::City, Control::Search, Control::Places, Control::Browse]);
        all.extend([
            Control::Place(0),
            Control::Place(7),
            Control::Brightness(0),
            Control::Brightness(2),
        ]);
        all.extend([Control::Startup, Control::Save, Control::Cancel]);
        for control in all {
            assert_eq!(node::control(node::of(control)), Some(control));
        }
        assert_eq!(
            [0, 19, 999, node::TEXTS]
                .map(node::control)
                .iter()
                .flatten()
                .count(),
            0
        );
    }

    #[test]
    fn colours_are_turned_round_and_mixed() {
        assert_eq!(bgr(0xff12_3456), 0x0056_3412);
        assert_eq!(mixed(0xffff_0000, 0xff00_00ff, 0.4), 0xff66_0099);
    }
}
