//! Alt+Space opens a box over everything. Typing finds apps from the Start menu,
//! Enter starts the selected one.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use nilam_core::apps::AppEntry;
use nilam_core::atomic_file::{read_all_text, write_all_text};
use nilam_core::layout::{Rect, SEARCH_WIDTH, search_box};
use nilam_core::search::{Choice, Rights, Search};
use nilam_core::store::Launches;
use nilam_core::text::round_to_i32;
use windows::Win32::Foundation::{HWND, POINT, RECT, SIZE};
use windows::core::Result;

use crate::log;
use crate::platform::access::{self, Change, Kind, Node, Request};
use crate::platform::background::{Background, ShellThread};
use crate::platform::canvas::{Area, Canvas, Color, Family, Font, Painter, Weight};
use crate::platform::edit::{EditBox, Lines, Style};
use crate::platform::imaging::Picture;
use crate::platform::window::{AltSpace, Cursor, Input, Key, Pointer, Window};
use crate::platform::{display, shell, start_menu};
use crate::theme::{self, WHITE};

/// What a screen reader knows the parts of the box by.
mod node {
    pub const TEXT: u32 = 1;
    pub const RESULTS: u32 = 2;
    /// The first row, the others after it.
    pub const ROWS: u32 = 10;
}

mod timer {
    pub const RETRY: usize = 1;
    pub const FIRST_SCAN: usize = 2;
}

/// Another program may have Alt+Space, and let go of it later.
const RETRY_MS: u32 = 15_000;
/// Not at once: the cards are being made and shown when the app starts.
const FIRST_SCAN_MS: u32 = 8000;
/// Apps older than this are read again when the box opens.
const FRESH: Duration = Duration::from_secs(120);

const TITLE: &str = "Nilam search";
/// Longer than any name, and short enough for an address.
const LONGEST: u16 = 200;

/// By [`AppEntry::key`]. A missing picture is remembered too.
type Icons = HashMap<String, Icon>;

enum Icon {
    /// Blank until it is there, which is usually before the next frame.
    Asked,
    Missing,
    Found(Picture),
}

enum Delivery {
    Apps(Vec<AppEntry>),
    Icon(String, Option<Picture>),
    /// The app with this key was started.
    Started(String),
    Nothing,
}

pub struct Launcher {
    painter: Rc<RefCell<Painter>>,
    scale: f64,
    file: PathBuf,
    launches: RefCell<Launches>,
    apps: RefCell<Option<Vec<AppEntry>>>,
    read_at: Cell<Option<Instant>>,
    is_reading: Cell<bool>,
    icons: RefCell<Icons>,
    work: Background<Delivery>,
    open: RefCell<Option<Rc<OpenBox>>>,
    alt_space: RefCell<Option<AltSpace>>,
    has_warned: Cell<bool>,
    /// Never shown: the hotkey, the timers and the work report here. Last,
    /// because the hotkey refers to it.
    window: Window,
}

/// The box while it is on screen. Made for each use: it opens in a moment, and
/// costs nothing in between.
struct OpenBox {
    search: RefCell<Search>,
    /// Which row the mouse is over, and which it was pressed on.
    hovered: Cell<Option<usize>>,
    pressed: Cell<Option<usize>>,
    /// The screen it is on.
    screen: Rect,
    places: Places,
    colors: Colors,
    shell: ShellThread,
    editor: Rc<EditBox>,
    /// Last, so that it closes after the text box is gone.
    window: Window,
}

impl Launcher {
    pub fn start(painter: Rc<RefCell<Painter>>, scale: f64, file: PathBuf) -> Result<Self> {
        let launcher = Self::new(painter, scale, file)?;
        launcher.take_alt_space();
        launcher.window.start_timer(timer::FIRST_SCAN, FIRST_SCAN_MS);
        Ok(launcher)
    }

    fn new(painter: Rc<RefCell<Painter>>, scale: f64, file: PathBuf) -> Result<Self> {
        let window = Window::hidden("NilamLauncher")?;
        Ok(Self {
            painter,
            scale,
            launches: RefCell::new(load(&file)),
            file,
            apps: RefCell::default(),
            read_at: Cell::new(None),
            is_reading: Cell::new(false),
            icons: RefCell::default(),
            work: Background::new(&window),
            open: RefCell::default(),
            alt_space: RefCell::default(),
            has_warned: Cell::new(false),
            window,
        })
    }

    /// Whether the window is one of the launcher's.
    pub fn owns(&self, window: HWND) -> bool {
        window == self.window.handle() || self.box_of(window).is_some()
    }

    fn take_alt_space(&self) {
        if self.alt_space.borrow().is_some() {
            return;
        }
        let taken = self.window.take_alt_space();
        if taken.is_some() {
            self.window.stop_timer(timer::RETRY);
            log::info("launcher", "Alt+Space registered");
        } else {
            if !self.has_warned.replace(true) {
                log::warn(
                    "launcher",
                    "Alt+Space is held by another app; trying again every 15 seconds",
                );
            }
            self.window.start_timer(timer::RETRY, RETRY_MS);
        }
        self.alt_space.replace(taken);
    }

    // ---- events -------------------------------------------------------------

    pub fn on_timer(&self, id: usize) {
        match id {
            timer::RETRY => self.take_alt_space(),
            timer::FIRST_SCAN => {
                self.window.stop_timer(id);
                // Opening the box before now has read the apps already.
                if self.read_at.get().is_none() {
                    self.read_apps();
                }
            }
            _ => {}
        }
    }

    pub fn on_alt_space(&self) {
        if self.is_open() {
            self.close();
        } else if let Err(error) = self.show() {
            log::error("launcher", &error);
            self.close();
        }
    }

    pub fn on_wake_up(&self) {
        let mut has_icons = false;
        while let Some(delivery) = self.work.next() {
            match delivery {
                Delivery::Apps(apps) => self.apps_arrived(apps),
                Delivery::Icon(key, picture) => {
                    let icon = picture.map_or(Icon::Missing, Icon::Found);
                    self.icons.borrow_mut().insert(key, icon);
                    has_icons = true;
                }
                Delivery::Started(key) => self.count(&key),
                Delivery::Nothing => {}
            }
        }
        let open = self.open.borrow().clone();
        if let Some(open) = open.filter(|_| has_icons) {
            self.paint(&open);
        }
    }

    pub fn on_input(&self, input: &Input) -> bool {
        let Some(open) = self.box_of(input.window) else {
            return false;
        };
        match input.key() {
            Some(Key::Escape) => self.close(),
            Some(Key::Enter { ctrl_shift }) => {
                let rights = if ctrl_shift {
                    Rights::Administrator
                } else {
                    Rights::User
                };
                let selected = open.search.borrow().selected();
                self.choose(&open, selected, rights);
            }
            Some(key @ (Key::Up | Key::Down)) => {
                open.search.borrow_mut().step(key == Key::Down);
                self.paint(&open);
                open.announce(Change::Selected);
            }
            _ => {
                let taken = open.editor.input(input);
                self.follow_editor(&open);
                // A row the mouse just left has to hear of it.
                return taken && !input.is_mouse_move();
            }
        }
        true
    }

    pub fn on_pointer(&self, window: HWND, pointer: Pointer<POINT>) {
        let Some(open) = self.box_of(window) else { return };
        let row = |at: POINT| open.places.row_at(at).filter(|row| *row < open.rows());
        let hovered = match pointer {
            Pointer::Press(at) | Pointer::Move(at) | Pointer::Release(at) => row(at),
            Pointer::Leave => None,
            Pointer::Lost => open.hovered.get(),
        };
        let is_new = open.hovered.replace(hovered) != hovered;
        match pointer {
            Pointer::Press(at) => {
                open.pressed.set(row(at));
                open.window.capture_mouse();
            }
            Pointer::Release(at) => {
                let pressed = open.pressed.take();
                Window::release_mouse();
                if let Some(row) = row(at).filter(|row| pressed == Some(*row)) {
                    self.choose(&open, row, Rights::User);
                    return;
                }
            }
            Pointer::Lost => open.pressed.set(None),
            Pointer::Move(_) | Pointer::Leave => {}
        }
        if is_new {
            self.paint(&open);
        }
    }

    pub fn cursor(&self, window: HWND, at: POINT) -> Cursor {
        match self.box_of(window) {
            Some(open) if open.editor.is_text(self.dip(at)) => Cursor::Text,
            _ => Cursor::Arrow,
        }
    }

    /// Runs `menu` for the text box, if that is where the mouse is.
    pub fn on_menu(&self, window: HWND, at: Option<POINT>, menu: impl FnOnce(&Window, &EditBox)) {
        if let Some(open) = self.box_of(window)
            && at.is_none_or(|at| open.editor.contains(self.dip(at)))
        {
            menu(&open.window, &open.editor);
            self.follow_editor(&open);
        }
    }

    /// The user turned to something else, or pressed Alt+F4.
    pub fn on_dismissed(&self, window: HWND) {
        if self.box_of(window).is_some() {
            self.close();
        }
    }

    pub fn contents(&self, window: HWND) -> Vec<Node> {
        self.box_of(window).map(|open| open.nodes()).unwrap_or_default()
    }

    pub fn on_request(&self, window: HWND, node: u32, request: Request) {
        let row = node.checked_sub(node::ROWS).filter(|_| request == Request::Press);
        if let (Some(open), Some(row)) = (self.box_of(window), row) {
            open.search.borrow_mut().select(row as usize);
            self.paint(&open);
            open.announce(Change::Selected);
        }
    }

    // ---- the box ------------------------------------------------------------

    fn is_open(&self) -> bool {
        self.open.borrow().is_some()
    }

    fn box_of(&self, window: HWND) -> Option<Rc<OpenBox>> {
        self.open
            .borrow()
            .as_ref()
            .filter(|open| open.window.handle() == window)
            .cloned()
    }

    fn show(&self) -> Result<()> {
        if self.read_at.get().is_none_or(|at| at.elapsed() > FRESH) {
            self.read_apps();
        }
        let open = Rc::new(OpenBox::new(self.scale, display::high_contrast())?);
        self.open.replace(Some(open.clone()));
        self.paint(&open);
        open.window.show_and_activate();
        Ok(())
    }

    fn close(&self) {
        // Out of the way first: closing the window makes Windows send messages
        // about it.
        if let Some(open) = self.open.take() {
            drop(open);
            // The largest thing this app ever paints, by far.
            self.painter.borrow_mut().forget_bitmap();
        }
    }

    fn follow_editor(&self, open: &OpenBox) {
        // The caret blinks too, but not for long: the whole box can be painted.
        let mut needs_paint = open.editor.take_needs_paint();
        let has_changed = open.editor.take_changed();
        if has_changed {
            let text = open.editor.text().unwrap_or_default();
            open.search
                .borrow_mut()
                .type_text(&text, self.apps.borrow().as_deref(), &self.launches.borrow());
            needs_paint = true;
        }
        if needs_paint {
            self.paint(open);
        }
        if has_changed {
            open.announce(Change::Contents);
            open.announce(Change::Selected);
        }
    }

    fn choose(&self, open: &OpenBox, row: usize, rights: Rights) {
        let chosen = open.search.borrow_mut().choose(row, rights);
        if let Some((choice, rights)) = chosen {
            self.run(open, choice, rights);
        } else {
            self.paint(open);
        }
    }

    /// Starts it, and closes the box.
    fn run(&self, open: &OpenBox, choice: Choice, rights: Rights) {
        // While the box still has the keyboard, so that what starts may take it.
        shell::hand_over_foreground();
        let start = move || {
            let started = match choice {
                Choice::App(app) => start_menu::start(&app, rights).map(|started| started.then(|| app.key())),
                Choice::Web(url) => start_menu::open(&url, "", Rights::User).map(|()| None),
                Choice::Finding => Ok(None),
            };
            match started {
                Ok(key) => key.map_or(Delivery::Nothing, Delivery::Started),
                Err(error) => {
                    log::error("launcher", &error);
                    Delivery::Nothing
                }
            }
        };
        // Not after the icons that are still to be read.
        match ShellThread::start() {
            Ok(shell) => self.work.run_on(&shell, start),
            Err(_) => self.work.run_on(&open.shell, start),
        }
        self.close();
    }

    fn count(&self, key: &str) {
        self.launches.borrow_mut().count(key);
        let text = self.launches.borrow().to_json();
        if let Err(error) = write_all_text(&self.file, &text) {
            log::error("launcher", &error);
        }
    }

    // ---- apps and icons -----------------------------------------------------

    fn read_apps(&self) {
        if self.is_reading.replace(true) {
            return;
        }
        match ShellThread::start() {
            Ok(shell) => self.work.run_on(&shell, || Delivery::Apps(start_menu::scan())),
            Err(error) => {
                log::error("launcher", &error);
                self.is_reading.set(false);
            }
        }
    }

    fn apps_arrived(&self, apps: Vec<AppEntry>) {
        self.is_reading.set(false);
        self.read_at.set(Some(Instant::now()));
        self.apps.replace(Some(apps));
        let Some(open) = self.open.borrow().clone() else {
            return;
        };
        let waiting = open
            .search
            .borrow_mut()
            .apps_changed(self.apps.borrow().as_deref(), &self.launches.borrow());
        if let Some((choice, rights)) = waiting {
            self.run(&open, choice, rights);
        } else {
            self.paint(&open);
            open.announce(Change::Contents);
        }
    }

    /// Has the icons read that the rows need and nobody asked for yet.
    fn ask_for_icons(&self, open: &OpenBox) {
        const SOURCE: f64 = 32.0;
        let pixels = |dip: f64| round_to_i32(dip * self.scale).unsigned_abs();
        let (source, side) = (pixels(SOURCE), open.places.icon_side);
        let mut icons = self.icons.borrow_mut();
        for row in open.search.borrow().rows() {
            let Choice::App(app) = &row.choice else { continue };
            let key = app.key();
            if !icons.contains_key(&key) {
                icons.insert(key.clone(), Icon::Asked);
                let app = app.clone();
                self.work.run_on(&open.shell, move || {
                    Delivery::Icon(key, start_menu::icon(&app, source, side))
                });
            }
        }
    }

    // ---- painting -----------------------------------------------------------

    fn dip(&self, at: POINT) -> (f32, f32) {
        #[expect(clippy::cast_possible_truncation, reason = "a place in the box")]
        let dip = |pixels: i32| (f64::from(pixels) / self.scale) as f32;
        (dip(at.x), dip(at.y))
    }

    fn paint(&self, open: &OpenBox) {
        self.ask_for_icons(open);
        let size = open.size();
        let spot = search_box(open.screen, f64::from(size.cy) / self.scale);
        let at = POINT {
            x: round_to_i32(spot.left * self.scale),
            y: round_to_i32(spot.top * self.scale),
        };
        let icons = self.icons.borrow();
        let draw = |canvas: &Canvas| open.draw(canvas, &icons);
        let painted = self
            .painter
            .borrow_mut()
            .paint(open.window.handle(), at, size, u8::MAX, None, draw);
        if let Err(error) = painted {
            log::error("launcher", &error);
        }
    }
}

/// Only the order of the results is lost with an unreadable file.
fn load(file: &std::path::Path) -> Launches {
    let text = read_all_text(file).unwrap_or_else(|error| {
        log::error("launcher", &error);
        None
    });
    Launches::from_json(&text.unwrap_or_default()).unwrap_or_else(|error| {
        log::error("launcher", &error);
        Launches::default()
    })
}

/// Where everything goes. Each step is rounded to whole pixels on its own, the
/// way the original's layout does it, so that lines stay sharp at any scale.
struct Places {
    scale: f32,
    /// Everything below is in pixels, but for the areas.
    icon_side: u32,
    edge: f32,
    divider: f32,
    rows: f32,
    row_height: f32,
    row_step: f32,
    /// The text box.
    input: Area,
}

impl Places {
    #[expect(clippy::cast_possible_truncation, reason = "a display scale, 1 to 5")]
    fn new(scale: f64) -> Self {
        /// Where the text of a row starts, too.
        const INPUT_LEFT: f32 = 1.0 + ROW_INDENT + ICON_SIDE + ICON_GAP;
        const LINE: f32 = 27.3;
        let scale = scale as f32;
        let px = |dip: f32| (dip * scale).round_ties_even().max(1.0);
        let width = (SEARCH_WIDTH as f32 * scale).round();
        let edge = px(1.0) + px(8.0);
        let (above, line) = (px(10.0), px(LINE));
        let divider = edge + 2.0 * above + line;
        let left = edge + px(INPUT_LEFT);
        let input = Area::new(left, edge + above, width - edge - px(14.0) - left, line);
        #[expect(clippy::cast_sign_loss, reason = "never below one")]
        let icon_side = px(ICON_SIDE) as u32;
        Self {
            scale,
            icon_side,
            edge,
            divider,
            rows: divider + (1.0 * scale).floor().max(1.0) + px(6.0) + 2.0 * px(1.0),
            row_height: px(48.0),
            row_step: px(48.0) + px(2.0),
            input: input.divided(scale),
        }
    }

    /// The nearest place that is not between two pixels.
    fn on_pixel(&self, dip: f32) -> f32 {
        (dip * self.scale).round() / self.scale
    }

    fn width(&self) -> f32 {
        #[expect(clippy::cast_possible_truncation, reason = "a constant")]
        let width = SEARCH_WIDTH as f32;
        (width * self.scale).round()
    }

    #[expect(clippy::cast_precision_loss, reason = "at most ten")]
    fn height(&self, rows: usize) -> f32 {
        /// All that is above and below the rows.
        const AROUND: f32 = 74.0;
        if rows == 0 {
            self.divider + (9.0 * self.scale).floor()
        } else {
            (AROUND * self.scale).round() + self.row_step * rows as f32
        }
    }

    /// The part of a row that can be clicked, in pixels.
    #[expect(clippy::cast_precision_loss, reason = "at most ten")]
    fn row(&self, index: usize) -> Area {
        let left = self.edge + self.scale.round_ties_even().max(1.0);
        Area::new(
            left,
            self.rows + self.row_step * index as f32,
            self.width() - self.edge - left,
            self.row_height,
        )
    }

    fn row_at(&self, at: POINT) -> Option<usize> {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a place in the box"
        )]
        let row = |x: f32, y: f32| {
            let index = ((y - self.rows) / self.row_step).floor();
            (index >= 0.0 && self.row(index as usize).contains((x, y))).then_some(index as usize)
        };
        #[expect(clippy::cast_precision_loss, reason = "a place in the box")]
        row(at.x as f32, at.y as f32)
    }
}

struct Colors {
    background: Color,
    border: Color,
    /// Glyphs, and what kind of app a row is.
    dim: Color,
    faint: Color,
    hovered: Color,
    selected: Color,
    /// Around the selected row, in a contrast theme.
    outline: Option<Color>,
    selected_text: u32,
}

impl Colors {
    fn new(high_contrast: bool) -> Self {
        if high_contrast {
            return Self {
                background: Color::argb(0xff00_0000),
                border: WHITE,
                dim: WHITE,
                faint: WHITE,
                hovered: Color::argb(0xff1a_1a1a),
                selected: Color::argb(0xff3a_3a3a),
                outline: Some(WHITE),
                selected_text: 0x0066_4e1e,
            };
        }
        Self {
            background: Color::argb(0xfc16_1619),
            border: theme::HAIRLINE,
            dim: theme::CAPTION,
            faint: theme::HINT,
            hovered: Color::argb(0x12ff_ffff),
            selected: Color::argb(0x24ff_ffff),
            outline: None,
            selected_text: 0x0075_5b2c,
        }
    }
}

const CORNER: f32 = 16.0;
/// That of the box, less the space between the two.
const ROW_CORNER: f32 = 8.0;
/// From the left of a row to its icon, and from there to its text.
const ROW_INDENT: f32 = 13.0;
const ICON_SIDE: f32 = 28.0;
const ICON_GAP: f32 = 14.0;
const HINT: &str = "Search apps";
const SEARCH_GLYPH: &str = "\u{e721}";
const APP_GLYPH: &str = "\u{e71d}";
const REFRESH_GLYPH: &str = "\u{e895}";
const GLOBE_GLYPH: &str = "\u{e774}";

const fn text(size: f32) -> Font {
    Font {
        family: Family::Text,
        size,
        weight: Weight::Regular,
    }
}

const fn glyph(size: f32) -> Font {
    Font {
        family: Family::Icons,
        ..text(size)
    }
}

impl OpenBox {
    fn new(scale: f64, high_contrast: bool) -> Result<Self> {
        let (places, colors) = (Places::new(scale), Colors::new(high_contrast));
        let style = Style {
            size: 20.0,
            lines: Lines::One(LONGEST),
            text: 0x00ff_ffff,
            selection: colors.selected_text,
            caret: WHITE,
        };
        let window = Window::popup(TITLE)?;
        Ok(Self {
            search: RefCell::default(),
            hovered: Cell::new(None),
            pressed: Cell::new(None),
            screen: display::work_area_under_mouse(),
            shell: ShellThread::start()?,
            editor: Rc::new(EditBox::new(&window, places.input, style, places.scale)?),
            places,
            colors,
            window,
        })
    }

    fn nodes(&self) -> Vec<Node> {
        let Ok(search) = self.search.try_borrow() else {
            return Vec::new();
        };
        let input = self.places.input.pixels(self.places.scale);
        let mut nodes = vec![Node {
            can_focus: true,
            is_focused: self.window.is_active(),
            ..Node::new(node::TEXT, Kind::Edit(self.editor.clone()), HINT, input)
        }];
        if let Some(last) = search.rows().len().checked_sub(1) {
            let row = |index| self.places.row(index).pixels(1.0);
            let all = RECT {
                bottom: row(last).bottom,
                ..row(0)
            };
            nodes.push(Node::new(node::RESULTS, Kind::List, "Results", all));
            nodes.extend(
                (node::ROWS..)
                    .zip(search.rows().iter().enumerate())
                    .map(|(id, (index, shown))| {
                        let kind = Kind::Item(index == search.selected());
                        Node {
                            parent: node::RESULTS,
                            ..Node::new(id, kind, shown.title.as_str(), row(index))
                        }
                    }),
            );
        }
        nodes
    }

    /// Of the results, or of the selected one.
    fn announce(&self, change: Change) {
        let selected = u32::try_from(self.search.borrow().selected()).unwrap_or(0);
        if change == Change::Contents {
            access::announce(&self.window, access::WINDOW, change);
        } else if self.rows() > 0 {
            access::announce(&self.window, node::ROWS + selected, change);
        }
    }

    fn rows(&self) -> usize {
        self.search.borrow().rows().len()
    }

    #[expect(clippy::cast_possible_truncation, reason = "whole pixels")]
    fn size(&self) -> SIZE {
        SIZE {
            cx: self.places.width() as i32,
            cy: self.places.height(self.rows()) as i32,
        }
    }

    fn draw(&self, canvas: &Canvas, icons: &Icons) -> Result<()> {
        let (places, colors, search) = (&self.places, &self.colors, self.search.borrow());
        let one = 1.0 / places.scale;
        let height = places.height(search.rows().len());
        let whole = Area::new(0.0, 0.0, places.width(), height).divided(places.scale);
        // The line has whole pixels, like every other.
        let line = places.scale.round_ties_even().max(1.0) * one;
        canvas.fill_rounded(whole.inset(line), CORNER - line / 2.0, colors.background)?;
        canvas.stroke_rounded(whole.inset(line / 2.0), CORNER, line, colors.border)?;

        let glass = canvas.line(SEARCH_GLYPH, glyph(18.0))?;
        let middle = places.input.top + places.input.height / 2.0;
        // Above the middle of the icons below.
        let column = places.input.left - ICON_GAP - ICON_SIDE / 2.0;
        let left = column - glass.width / 2.0;
        canvas.draw(&glass, left, middle - glass.height / 2.0 + 1.0, colors.dim)?;
        if self.editor.is_empty() {
            let hint = canvas.line(HINT, text(20.0))?;
            let top = middle - hint.height / 2.0;
            canvas.draw(&hint, places.input.left + 1.0, top, colors.faint)?;
        }
        self.editor.draw(canvas)?;
        if search.rows().is_empty() {
            return Ok(());
        }

        let across = places.width() - 2.0 * places.edge - 12.0 * places.scale;
        let divider = Area::new(
            places.edge + 6.0 * places.scale,
            places.divider,
            across,
            places.scale.floor().max(1.0),
        );
        canvas.fill_rounded(divider.divided(places.scale), 0.0, colors.border)?;
        for (index, row) in search.rows().iter().enumerate() {
            let area = places.row(index).divided(places.scale);
            // What lights up leaves room for the outline, there or not.
            let (inner, corner) = (area.inset(line), ROW_CORNER - line / 2.0);
            if index == search.selected() {
                canvas.fill_rounded(inner, corner, colors.selected)?;
                if let Some(outline) = colors.outline {
                    canvas.stroke_rounded(area.inset(line / 2.0), ROW_CORNER, line, outline)?;
                }
            } else if self.hovered.get() == Some(index) {
                canvas.fill_rounded(inner, corner, colors.hovered)?;
            }
            let icon = match &row.choice {
                Choice::Finding => Err(REFRESH_GLYPH),
                Choice::Web(_) => Err(GLOBE_GLYPH),
                Choice::App(app) => match icons.get(&app.key()) {
                    Some(Icon::Found(picture)) => Ok(Some(picture)),
                    Some(Icon::Missing) => Err(APP_GLYPH),
                    Some(Icon::Asked) | None => Ok(None),
                },
            };
            self.draw_row(canvas, area, icon, &row.title, row.label)?;
        }
        Ok(())
    }

    fn draw_row(
        &self,
        canvas: &Canvas,
        area: Area,
        icon: std::result::Result<Option<&Picture>, &str>,
        title: &str,
        label: &str,
    ) -> Result<()> {
        const LABEL_GAP: f32 = 12.0;
        const LABEL_INDENT: f32 = 15.0;
        #[expect(clippy::cast_precision_loss, reason = "a few dozen pixels")]
        let side = self.places.icon_side as f32 / self.places.scale;
        let middle = area.top + area.height / 2.0;
        let left = self.places.on_pixel(area.left + ROW_INDENT);
        match icon {
            Ok(Some(picture)) => {
                let square = Area::new(left, self.places.on_pixel(middle - side / 2.0), side, side);
                canvas.picture(picture, square, 0.0)?;
            }
            Ok(None) => {}
            Err(symbol) => {
                let symbol = canvas.line(symbol, glyph(20.0))?;
                let x = left + (side - symbol.width) / 2.0;
                canvas.draw(&symbol, x, middle - symbol.height / 2.0, self.colors.dim)?;
            }
        }
        let label = canvas.line(label, text(12.0))?;
        let end = area.left + area.width - LABEL_INDENT - label.width;
        canvas.draw(&label, end, middle - label.height / 2.0, self.colors.faint)?;
        let start = left + side + ICON_GAP;
        let title = canvas.line_within(title, text(15.0), end - LABEL_GAP - start)?;
        canvas.draw(&title, start, middle - title.height / 2.0, WHITE)
    }
}

#[cfg(test)]
mod tests {
    use nilam_core::apps::AppKind;
    use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_DOWN, VK_ESCAPE, VK_RETURN, VK_UP};

    use super::*;

    fn launcher(name: &str, apps: Option<Vec<AppEntry>>) -> Launcher {
        launcher_at(name, apps, 1.5, false)
    }

    fn launcher_at(name: &str, apps: Option<Vec<AppEntry>>, scale: f64, high_contrast: bool) -> Launcher {
        let painter = Painter::new(scale, shell::find_above(std::path::Path::new("fonts"))).unwrap();
        let file = std::env::temp_dir().join(format!("nilam-{name}-{}.json", std::process::id()));
        let launcher = Launcher::new(Rc::new(RefCell::new(painter)), scale, file).unwrap();
        launcher.apps.replace(apps);
        // Not shown, and so not in the way of whoever uses the computer.
        launcher
            .open
            .replace(Some(Rc::new(OpenBox::new(scale, high_contrast).unwrap())));
        launcher
    }

    fn some_apps() -> Vec<AppEntry> {
        [
            ("Visual Studio Code", AppKind::Shortcut, r"C:\none\Code.lnk"),
            ("Visual Studio 2022", AppKind::Shortcut, r"C:\none\VS.url"),
            ("Visma", AppKind::Packaged, "Visma_0000000000000!App"),
            (
                "Vista Tools With A Very Long Name That Has To End Somewhere Before The Label On The Right",
                AppKind::Program,
                r"C:\none\vista.exe",
            ),
        ]
        .map(|(name, kind, target)| AppEntry::new(name, kind, target))
        .into()
    }

    fn open(launcher: &Launcher) -> Rc<OpenBox> {
        launcher.open.borrow().clone().unwrap()
    }

    fn type_text(launcher: &Launcher, text: &str) {
        let open = open(launcher);
        for unit in text.encode_utf16() {
            for input in Input::typed(&open.window, unit) {
                launcher.on_input(&input);
            }
        }
    }

    fn press(launcher: &Launcher, key: VIRTUAL_KEY) {
        let input = Input::pressed(&open(launcher).window, key);
        assert!(launcher.on_input(&input), "the key is not passed on");
    }

    fn selected(launcher: &Launcher) -> String {
        let open = open(launcher);
        let search = open.search.borrow();
        search.rows()[search.selected()].title.clone()
    }

    #[test]
    fn it_is_as_large_as_the_original_in_every_state() {
        // Measured in the original's window at 150%.
        let places = Places::new(1.5);
        let heights = [0, 1, 5, 6].map(|rows| places.height(rows));
        assert_eq!(heights, [98.0, 186.0, 486.0, 561.0]);
        assert_eq!(places.width(), 960.0);
        assert_eq!(places.row(0), Area::new(16.0, 99.0, 930.0, 72.0));
        assert_eq!(places.row(4), Area::new(16.0, 399.0, 930.0, 72.0));
        assert_eq!(places.divider, 85.0);
        assert_eq!(places.icon_side, 42);
        // Between two rows is no row.
        let row = |x, y| places.row_at(POINT { x, y });
        assert_eq!(
            [row(16, 99), row(500, 170), row(500, 172), row(500, 174)],
            [Some(0), Some(0), None, Some(1)]
        );
        assert_eq!([row(15, 99), row(946, 99), row(500, 98)], [None; 3]);
    }

    #[test]
    fn typing_finds_and_keys_move() {
        let launcher = launcher("keys", Some(some_apps()));
        type_text(&launcher, "vis");
        assert_eq!(open(&launcher).rows(), 5);
        assert_eq!(selected(&launcher), "Visma");
        press(&launcher, VK_DOWN);
        assert_eq!(selected(&launcher), "Visual Studio 2022");
        press(&launcher, VK_UP);
        press(&launcher, VK_UP);
        assert_eq!(selected(&launcher), "Search the web for \u{201c}vis\u{201d}");
        // Typing starts over at the best match.
        type_text(&launcher, "u");
        assert_eq!(selected(&launcher), "Visual Studio 2022");
        assert_eq!(open(&launcher).editor.text().unwrap(), "visu");
        press(&launcher, VK_ESCAPE);
        assert!(!launcher.is_open());
    }

    #[test]
    fn enter_waits_for_the_apps_and_leaves_the_text_alone() {
        let launcher = launcher("waits", None);
        type_text(&launcher, "zzz\r");
        press(&launcher, VK_RETURN);
        assert_eq!(selected(&launcher), "Finding apps\u{2026}");
        assert_eq!(open(&launcher).editor.text().unwrap(), "zzz");
        // Nothing was found, so nothing is started or sent anywhere.
        launcher.apps_arrived(Vec::new());
        assert_eq!(selected(&launcher), "Search the web for \u{201c}zzz\u{201d}");
        assert!(launcher.is_open());
    }

    #[test]
    fn rows_light_up_under_the_mouse_and_take_a_whole_click() {
        let launcher = launcher("mouse", None);
        type_text(&launcher, "zzz");
        let open = open(&launcher);
        let window = open.window.handle();
        let (first, second, text) = (
            POINT { x: 300, y: 130 },
            POINT { x: 300, y: 210 },
            POINT { x: 300, y: 50 },
        );
        // The way the window's procedure passes it on.
        let move_to = |at| {
            if !launcher.on_input(&Input::mouse_move(&open.window, at)) {
                launcher.on_pointer(window, Pointer::Move(at));
            }
            open.hovered.get()
        };
        assert_eq!(
            [move_to(first), move_to(second), move_to(text)],
            [Some(0), Some(1), None]
        );
        assert!(
            launcher.cursor(window, text) == Cursor::Text && launcher.cursor(window, first) == Cursor::Arrow
        );

        // Pressed on one row and let go on the other, which would be the web.
        launcher.on_pointer(window, Pointer::Press(first));
        launcher.on_pointer(window, Pointer::Release(second));
        assert!(launcher.is_open());
        assert_eq!(open.search.borrow().selected(), 0);
    }

    /// With `NILAM_SAMPLES` set to a folder, the pictures are left there. What is
    /// typed is only in its place at the system's own scale: the text engine goes
    /// by that, and so does the app.
    #[test]
    fn every_state_can_be_painted() {
        for (scale, high_contrast) in [
            (1.0, false),
            (1.25, false),
            (1.5, false),
            (1.75, false),
            (2.0, false),
            (1.5, true),
        ] {
            let launcher = launcher_at("samples", Some(some_apps()), scale, high_contrast);
            let missing = some_apps().into_iter().map(|app| (app.key(), Icon::Missing));
            launcher.icons.borrow_mut().extend(missing);
            let open = open(&launcher);
            for (name, text) in [("empty", ""), ("found", "vis"), ("web", "zzz  Qq&\u{fc}")] {
                open.editor.set_text(text).unwrap();
                open.search.borrow_mut().type_text(
                    text,
                    launcher.apps.borrow().as_deref(),
                    &Launches::default(),
                );
                let icons = launcher.icons.borrow();
                let mut painter = launcher.painter.borrow_mut();
                let (size, draw) = (open.size(), |canvas: &Canvas| open.draw(canvas, &icons));
                let whole = painter.sample(size, None, draw).unwrap();
                assert!(
                    whole.iter().any(|&value| value > 120),
                    "{name} at {scale} is blank"
                );
                if let Some(folder) = std::env::var_os("NILAM_SAMPLES") {
                    let contrast = if high_contrast { "-contrast" } else { "" };
                    let file = format!("search-{name}{contrast}-{scale}-{}x{}.bgra", size.cx, size.cy);
                    std::fs::write(PathBuf::from(folder).join(file), whole).unwrap();
                }
            }
        }
    }

    #[test]
    fn the_box_takes_no_more_than_fits_an_address() {
        let launcher = launcher("long", Some(Vec::new()));
        type_text(&launcher, &"x".repeat(250));
        assert_eq!(open(&launcher).editor.text().unwrap().len(), 200);
    }
}
