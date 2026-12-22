//! The application: builds the cards, owns what they share and reacts to the
//! machine changing under them. What a card shows lives in that card's module.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use nilam_core::atomic_file::{read_all_text, write_all_text};
use nilam_core::layout::{self, CardId, Plan, Point, Rect};
use nilam_core::settings::Settings;
use nilam_core::store::{Layout, StateDir};
use windows::Win32::Foundation::{HWND, POINT, SIZE};
use windows::core::Result;

use crate::cards::{self, Card, Context, Event, Open};
use crate::clear_taskbar::ClearTaskbar;
use crate::desktop_layer::DesktopLayer;
use crate::edit_menu;
use crate::launcher::Launcher;
use crate::log;
use crate::platform::access::{Node, Request};
use crate::platform::canvas::{Area, Canvas, Painter};
use crate::platform::edit::EditBox;
use crate::platform::machine::{self, Machine};
use crate::platform::network::NetworkWatch;
use crate::platform::taskbar::Helper;
use crate::platform::tray::Tray;
use crate::platform::window::{
    self, Cursor, Handler, Input, ItemState, MenuItem, News, Pointer, TrayClick, Window,
};
use crate::platform::{display, shell, signal};
use crate::settings;
use crate::theme::Theme;

/// Timers, by what they are for. All but the first two and the statistics run
/// once and are started again when there is something to wait for, so a burst of
/// events turns into one piece of work.
mod timer {
    pub const MINUTE: usize = 1;
    pub const DESKTOP: usize = 2;
    pub const DESKTOP_SETTLED: usize = 3;
    pub const SAVE_LAYOUT: usize = 4;
    pub const ENVIRONMENT_SETTLED: usize = 5;
    pub const FADE: usize = 6;
    pub const STATS: usize = 7;
    pub const WAKE: usize = 8;
}

mod command {
    pub const LOCK: u32 = 1;
    pub const RESET: u32 = 2;
    pub const EXIT: u32 = 3;
    pub const SETTINGS: u32 = 4;
    /// A card's own entries start here.
    pub const CARD: u32 = 100;
}

const STATS_MS: u32 = 3000;
/// The network is rarely up the instant the computer is.
const WAKE_MS: u32 = 5000;
const FADE_STEP_MS: u32 = 15;
/// Per step: a card is fully in after about a quarter of a second.
const FADE_STEP: u8 = 15;

pub fn run(state: StateDir, exit: &signal::Event, reload: &signal::Event) -> Result<()> {
    let app = Rc::new(App::new(state)?);
    let _handler = window::set_handler(app.clone());
    app.show_tray_icon();
    app.build_cards()?;
    app.start_extras();
    app.hub.start_timer(timer::DESKTOP, 3000);
    app.hub.start_timer(timer::STATS, STATS_MS);
    log::info(
        "app",
        &format!(
            "started {}, {} card(s)",
            env!("CARGO_PKG_VERSION"),
            app.cards.borrow().len()
        ),
    );

    window::run_messages(&[exit, reload], |signal| {
        let keep_running = signal != 0;
        if keep_running {
            app.reload_settings();
        }
        keep_running
    })?;
    app.save_all();
    app.cards.take();
    app.clear_taskbar.take();
    app.launcher.take();
    log::info("app", "exit");
    Ok(())
}

struct CardWindow {
    id: CardId,
    /// The default spot, where "Reset positions" puts the card.
    home: Cell<Rect>,
    alpha: Cell<u8>,
    /// The card's text box, kept here too: its messages arrive while the card
    /// itself may be busy.
    editor: Option<Rc<EditBox>>,
    card: RefCell<Box<dyn Card>>,
    /// What the window is called now.
    title: RefCell<String>,
    /// Last, so that it closes after everything that uses it is gone.
    window: Window,
}

impl CardWindow {
    /// The title is what a screen reader reads out, so it is only touched when
    /// there is something new to read.
    fn set_title(&self) {
        let title = self.card.borrow().description();
        if *self.title.borrow() != title {
            self.window.set_title(&title);
            self.title.replace(title);
        }
    }
}

struct App {
    state: StateDir,
    settings: RefCell<Settings>,
    layout: RefCell<Layout>,
    theme: Cell<Theme>,
    scale: f64,
    painter: Rc<RefCell<Painter>>,
    cards: RefCell<Vec<Rc<CardWindow>>>,
    /// These two are there while their setting is on.
    launcher: RefCell<Option<Rc<Launcher>>>,
    clear_taskbar: RefCell<Option<Rc<ClearTaskbar>>>,
    desktop: DesktopLayer,
    machine: Machine,
    tray: Tray,
    _network: Option<NetworkWatch>,
    /// Never shown. Timers, the tray icon's clicks and Windows' broadcasts
    /// arrive here. Last, because the icon and the network watch refer to it.
    hub: Window,
}

impl App {
    fn new(state: StateDir) -> Result<Self> {
        let settings = settings::load(&state);
        let scale = display::scale();
        let hub = Window::hidden("Nilam")?;
        let painter = Painter::new(scale, shell::find_above(Path::new("fonts")))?;
        Ok(Self {
            layout: RefCell::new(load_layout(&state)),
            theme: Cell::new(Theme::new(settings.card_opacity, display::high_contrast())),
            settings: RefCell::new(settings),
            state,
            scale,
            painter: Rc::new(RefCell::new(painter)),
            cards: RefCell::default(),
            launcher: RefCell::default(),
            clear_taskbar: RefCell::default(),
            desktop: DesktopLayer::new()?,
            machine: Machine::new(),
            tray: Tray::new(&hub),
            _network: NetworkWatch::start(hub.waker()),
            hub,
        })
    }

    // ---- building -----------------------------------------------------------

    /// The default spot of every card the user wants, for the screen as it is now.
    fn plan(&self, areas: &[Rect]) -> Plan {
        let settings = self.settings.borrow();
        let battery = machine::battery().is_some();
        let wanted: Vec<CardId> = CardId::ALL
            .into_iter()
            .filter(|&card| settings.is_card_enabled(card) && (card != CardId::Battery || battery))
            .collect();
        layout::plan(areas.first().copied().unwrap_or_default(), &wanted)
    }

    fn build_cards(&self) -> Result<()> {
        let areas = display::work_areas();
        let plan = self.plan(&areas);
        let mut built = Vec::new();
        for &(id, home) in &plan.cards {
            let window = Window::card(id.name(), cards::takes_focus(id))?;
            let card = cards::create(id, &self.settings.borrow(), &window, self.scale, &self.state);
            let card = match card {
                Ok(card) => card,
                Err(error) => {
                    // The other cards are still worth showing.
                    log::error(id.name(), &error);
                    continue;
                }
            };
            let dragged = self.layout.borrow().get(id.name());
            window.move_to(self.to_pixels(layout::place(dragged, home, &areas)))?;
            built.push(Rc::new(CardWindow {
                id,
                home: Cell::new(home),
                alpha: Cell::new(0),
                editor: card.editor(),
                card: RefCell::new(card),
                title: RefCell::default(),
                window,
            }));
        }
        self.cards.borrow_mut().clone_from(&built);
        let stats = self.machine.read();
        for card in &built {
            for event in [
                Event::Room(plan.banner_max_text_width),
                Event::Stats(&stats),
                Event::Shown,
            ] {
                self.tell(card, &event);
            }
            self.paint(card);
            card.window.show();
            self.desktop.place(&card.window);
        }
        self.hub.start_timer(timer::FADE, FADE_STEP_MS);
        self.wait_for_the_minute();
        Ok(())
    }

    fn rebuild(&self) {
        self.tell_all(&Event::Flush);
        let settings = self.settings.borrow().clone();
        self.theme
            .set(Theme::new(settings.card_opacity, display::high_contrast()));
        drop(self.cards.take());
        if let Err(error) = self.build_cards() {
            log::error("app", &error);
        }
    }

    fn reload_settings(&self) {
        *self.settings.borrow_mut() = settings::load(&self.state);
        self.start_extras();
        self.rebuild();
        log::info("settings", "applied what the settings window saved");
    }

    /// Starts or ends what is not a card, as the settings say. Neither is worth
    /// losing the cards over.
    fn start_extras(&self) {
        let (wants_launcher, wants_clear) = {
            let settings = self.settings.borrow();
            (settings.launcher, settings.clear_taskbar)
        };
        if wants_clear != self.clear_taskbar.borrow().is_some() {
            self.clear_taskbar.take();
            if wants_clear {
                match Helper::find() {
                    Ok(helper) => match ClearTaskbar::start(helper) {
                        Ok(started) => {
                            let started = Rc::new(started);
                            self.clear_taskbar.replace(Some(started.clone()));
                            started.refresh();
                        }
                        Err(error) => log::error("taskbar", &error),
                    },
                    Err(why) => log::info("taskbar", &format!("no clear taskbar here: {why}")),
                }
            }
        }
        if wants_launcher != self.launcher.borrow().is_some() {
            self.launcher.take();
            if wants_launcher {
                let file = self.state.file("launcher.json");
                match Launcher::start(self.painter.clone(), self.scale, file) {
                    Ok(started) => {
                        self.launcher.replace(Some(Rc::new(started)));
                    }
                    Err(error) => log::error("launcher", &error),
                }
            }
        }
    }

    // ---- events -------------------------------------------------------------

    /// The launcher, if this window is one of its own.
    fn launcher_of(&self, window: HWND) -> Option<Rc<Launcher>> {
        self.launcher
            .borrow()
            .as_ref()
            .filter(|launcher| launcher.owns(window))
            .cloned()
    }

    fn clear_taskbar(&self) -> Option<Rc<ClearTaskbar>> {
        self.clear_taskbar.borrow().clone()
    }

    fn clear_taskbar_of(&self, window: HWND) -> Option<Rc<ClearTaskbar>> {
        self.clear_taskbar()
            .filter(|taskbar| taskbar.window().handle() == window)
    }

    /// Passes an event on, and does what the card wants done about it.
    /// True if a press was for something on the card.
    fn tell(&self, card: &CardWindow, event: &Event) -> bool {
        // Busy only if Windows called back in the middle of handling another
        // event. That one repaints anyway, and nothing else is lost by waiting.
        let Ok(mut content) = card.card.try_borrow_mut() else {
            return false;
        };
        let settings = self.settings.borrow();
        let mut cx = Context::new(&settings, &card.window);
        content.handle(event, &mut cx);
        let Context {
            repaint,
            repaint_part,
            handled,
            open,
            ..
        } = cx;
        // Everything below may come back here.
        drop((content, settings));
        if repaint {
            card.set_title();
            self.paint(card);
        } else if let Some(part) = repaint_part {
            self.paint_part(card, part);
        }
        match open {
            Some(Open::Settings) => Self::open_settings(),
            Some(Open::Url(url)) => {
                if let Err(error) = shell::open_url(url) {
                    log::error("app", &error);
                }
            }
            None => {}
        }
        handled
    }

    fn tell_all(&self, event: &Event) {
        for card in self.open_cards() {
            self.tell(&card, event);
        }
    }

    fn card_of(&self, window: HWND) -> Option<Rc<CardWindow>> {
        self.cards
            .borrow()
            .iter()
            .find(|card| card.window.handle() == window)
            .cloned()
    }

    /// Catches up with a text box after it was given something to do.
    fn follow_editor(&self, card: &CardWindow, editor: &EditBox) {
        if editor.take_changed() {
            self.tell(card, &Event::Edited);
        }
        if editor.take_needs_paint() {
            self.paint(card);
        }
    }

    /// Of the mouse, on the card.
    fn dip(&self, at: POINT) -> cards::At {
        #[expect(clippy::cast_possible_truncation, reason = "a place on a card")]
        let dip = |pixels: i32| (f64::from(pixels) / self.scale) as f32;
        (dip(at.x), dip(at.y))
    }

    fn press(&self, card: &CardWindow, at: cards::At) {
        if self.tell(card, &Event::Pointer(Pointer::Press(at))) {
            // Follow the button until it is let go, wherever that is.
            card.window.capture_mouse();
        } else if !self.drag(card) {
            self.tell(card, &Event::Click);
        }
    }

    fn open_settings() {
        if let Err(error) = shell::open_settings() {
            log::error("settings", &error);
        }
    }

    fn show_tray_icon(&self) {
        if !self.tray.show() {
            // While Windows signs in there may be no taskbar yet. It says so
            // when there is.
            log::warn("tray", "the notification icon could not be added yet");
        }
    }

    // ---- showing ------------------------------------------------------------

    fn paint_part(&self, card: &CardWindow, part: Area) {
        let (size, theme) = (self.size(card.id), self.theme.get());
        let content = card.card.borrow();
        let draw = |canvas: &Canvas| content.paint(canvas, &theme);
        let painted =
            self.painter
                .borrow_mut()
                .paint_part(card.window.handle(), size, card.alpha.get(), part, draw);
        if let Err(error) = painted {
            log::error(card.id.name(), &error);
        }
    }

    fn size(&self, card: CardId) -> SIZE {
        let (width, height) = card.size();
        SIZE {
            cx: self.pixels(width),
            cy: self.pixels(height),
        }
    }

    fn paint(&self, card: &CardWindow) {
        let size = self.size(card.id);
        let theme = self.theme.get();
        let painted = card.window.position().and_then(|at| {
            let content = card.card.borrow();
            let shadow = content.shadow();
            let draw = |canvas: &Canvas| content.paint(canvas, &theme);
            self.painter
                .borrow_mut()
                .paint(card.window.handle(), at, size, card.alpha.get(), shadow, draw)
        });
        if let Err(error) = painted {
            log::error(card.id.name(), &error);
        }
    }

    /// Shows the new minute.
    fn refresh(&self) {
        self.tell_all(&Event::Minute);
        self.wait_for_the_minute();
    }

    fn wait_for_the_minute(&self) {
        // A little late rather than a little early, which would show the old
        // minute for another sixty seconds.
        const MARGIN_MS: u32 = 50;
        self.hub
            .start_timer(timer::MINUTE, display::milliseconds_to_next_minute() + MARGIN_MS);
    }

    fn fade(&self) {
        let mut fading = false;
        for card in self.open_cards() {
            if card.alpha.get() < u8::MAX {
                card.alpha.set(card.alpha.get().saturating_add(FADE_STEP));
                if let Err(error) = Painter::set_alpha(card.window.handle(), card.alpha.get()) {
                    log::error(card.id.name(), &error);
                }
                fading |= card.alpha.get() < u8::MAX;
            }
        }
        if !fading {
            self.hub.stop_timer(timer::FADE);
        }
    }

    /// A copy of the list, so that no borrow is held while windows are touched.
    fn open_cards(&self) -> Vec<Rc<CardWindow>> {
        self.cards.borrow().clone()
    }

    fn sync_desktop(&self) {
        let cards = self.open_cards();
        // A card being typed in is in front on purpose.
        let resting = cards
            .iter()
            .map(|card| &card.window)
            .filter(|window| !window.is_active());
        self.desktop.sync(resting);
    }

    // ---- positions ----------------------------------------------------------

    fn pixels(&self, dip: f64) -> i32 {
        nilam_core::text::round_to_i32(dip * self.scale)
    }

    fn to_pixels(&self, spot: Rect) -> POINT {
        POINT {
            x: self.pixels(spot.left),
            y: self.pixels(spot.top),
        }
    }

    fn spot(&self, card: &CardWindow) -> Option<Point> {
        let at = card.window.position().ok()?;
        Some(Point {
            left: f64::from(at.x) / self.scale,
            top: f64::from(at.y) / self.scale,
        })
    }

    /// False if the card did not move, and it was just a click.
    fn drag(&self, card: &CardWindow) -> bool {
        if self.layout.borrow().locked {
            return false;
        }
        let before = card.window.position();
        card.window.drag();
        let after = card.window.position();
        self.desktop.place(&card.window);
        // Saved only here, at the end of a drag, never when the app itself moves
        // a card: a card nobody moved follows each screen's own layout.
        if before == after {
            return false;
        }
        let Some(spot) = self.spot(card) else { return true };
        let spot = Point {
            left: layout::snap(spot.left),
            top: layout::snap(spot.top),
        };
        let _ = card.window.move_to(POINT {
            x: self.pixels(spot.left),
            y: self.pixels(spot.top),
        });
        self.layout.borrow_mut().set(card.id.name(), spot);
        self.hub.start_timer(timer::SAVE_LAYOUT, 400);
        true
    }

    /// Monitors came, went or moved, the taskbar moved, or a contrast theme was
    /// switched.
    fn environment_settled(&self) {
        if display::high_contrast() != self.theme.get().high_contrast {
            self.rebuild();
            return;
        }
        let areas = display::work_areas();
        let plan = self.plan(&areas);
        self.tell_all(&Event::Room(plan.banner_max_text_width));
        for card in self.open_cards() {
            if let Some(home) = plan.spot(card.id) {
                card.home.set(home);
            }
            // A dragged card is checked where it is now, because Windows moves
            // windows off a monitor that goes away.
            let saved = self.layout.borrow().get(card.id.name());
            let dragged = saved.and_then(|_| self.spot(&card));
            let fit = layout::place(dragged, card.home.get(), &areas);
            if card.window.position().is_ok_and(|at| at == self.to_pixels(fit)) {
                continue;
            }
            let _ = card.window.move_to(self.to_pixels(fit));
            if dragged.is_some() {
                self.layout.borrow_mut().set(
                    card.id.name(),
                    Point {
                        left: fit.left,
                        top: fit.top,
                    },
                );
                self.hub.start_timer(timer::SAVE_LAYOUT, 400);
            }
        }
        self.refresh();
        if let Some(taskbar) = self.clear_taskbar() {
            taskbar.refresh();
        }
    }

    fn reset_positions(&self) {
        let plan = self.plan(&display::work_areas());
        for card in self.open_cards() {
            if let Some(home) = plan.spot(card.id) {
                card.home.set(home);
            }
            let _ = card.window.move_to(self.to_pixels(card.home.get()));
        }
        // Forgotten rather than saved as the defaults, so the cards go on
        // following each screen.
        self.layout.borrow_mut().clear();
        self.save_layout();
    }

    fn save_layout(&self) {
        self.hub.stop_timer(timer::SAVE_LAYOUT);
        let text = self.layout.borrow().to_json();
        if let Err(error) = write_all_text(&self.state.file("layout.json"), &text) {
            log::error("layout", &error);
        }
    }

    /// Everything not on disk yet: the cards' own content too.
    fn save_all(&self) {
        self.tell_all(&Event::Flush);
        self.save_layout();
    }

    // ---- menus --------------------------------------------------------------

    /// The menu of a card, or of the tray icon.
    fn show_menu(&self, card: Option<&CardWindow>) {
        let locked = self.layout.borrow().locked;
        let mut items = Vec::new();
        if let Some(card) = card {
            items.extend(card.card.borrow().menu().into_iter().map(|item| match item {
                MenuItem::Command { id, text, state } => MenuItem::Command {
                    id: id + command::CARD,
                    text,
                    state,
                },
                separator @ MenuItem::Separator => separator,
            }));
            if !items.is_empty() {
                items.push(MenuItem::Separator);
            }
        }
        items.extend([
            MenuItem::new(command::SETTINGS, "Settings..."),
            MenuItem::Command {
                id: command::LOCK,
                text: "Lock positions",
                state: if locked {
                    ItemState::Checked
                } else {
                    ItemState::Plain
                },
            },
            MenuItem::new(command::RESET, "Reset positions"),
            MenuItem::Separator,
            MenuItem::new(command::EXIT, "Exit widgets"),
        ]);
        let owner = card.map_or(&self.hub, |card| &card.window);
        match self.hub.popup_menu(owner, &items) {
            Ok(Some(command::SETTINGS)) => Self::open_settings(),
            Ok(Some(command::LOCK)) => {
                self.layout.borrow_mut().locked = !locked;
                self.save_layout();
            }
            Ok(Some(command::RESET)) => self.reset_positions(),
            Ok(Some(command::EXIT)) => window::quit(),
            Ok(Some(id)) => {
                if let (Some(card), Some(id)) = (card, id.checked_sub(command::CARD)) {
                    self.tell(card, &Event::Command(id));
                }
            }
            Ok(None) => {}
            Err(error) => log::error("menu", &error),
        }
    }
}

impl Handler for App {
    fn on_input(&self, input: &Input) -> bool {
        if let Some(launcher) = self.launcher_of(input.window) {
            return launcher.on_input(input);
        }
        let Some(card) = self.card_of(input.window) else {
            return false;
        };
        let Some(editor) = &card.editor else { return false };
        let taken = editor.input(input);
        self.follow_editor(&card, editor);
        taken
    }

    fn on_timer(&self, window: HWND, id: usize) {
        if window != self.hub.handle() {
            if let Some(card) = self.card_of(window) {
                self.tell(&card, &Event::Timer(id));
            } else if let Some(taskbar) = self.clear_taskbar_of(window) {
                taskbar.on_timer(id);
            } else if let Some(launcher) = self.launcher_of(window) {
                launcher.on_timer(id);
            }
            return;
        }
        match id {
            timer::MINUTE => self.refresh(),
            timer::DESKTOP => self.sync_desktop(),
            timer::FADE => self.fade(),
            timer::STATS => self.tell_all(&Event::Stats(&self.machine.read())),
            timer::DESKTOP_SETTLED => {
                self.hub.stop_timer(id);
                self.sync_desktop();
            }
            timer::ENVIRONMENT_SETTLED => {
                self.hub.stop_timer(id);
                self.environment_settled();
            }
            timer::WAKE => {
                self.hub.stop_timer(id);
                self.tell_all(&Event::Wake);
            }
            timer::SAVE_LAYOUT => self.save_layout(),
            _ => {}
        }
    }

    fn on_pointer(&self, window: HWND, pointer: Pointer<POINT>) {
        if let Some(launcher) = self.launcher_of(window) {
            launcher.on_pointer(window, pointer);
            return;
        }
        let Some(card) = self.card_of(window) else { return };
        match pointer.map(|at| self.dip(at)) {
            Pointer::Press(at) => self.press(&card, at),
            released @ Pointer::Release(_) => {
                self.tell(&card, &Event::Pointer(released));
                Window::release_mouse();
            }
            other => {
                self.tell(&card, &Event::Pointer(other));
            }
        }
    }

    fn cursor(&self, window: HWND, at: POINT) -> Cursor {
        if let Some(launcher) = self.launcher_of(window) {
            return launcher.cursor(window, at);
        }
        self.card_of(window)
            .map_or(Cursor::Arrow, |card| card.card.borrow().cursor(self.dip(at)))
    }

    fn on_menu(&self, window: HWND, at: Option<POINT>) {
        if let Some(launcher) = self.launcher_of(window) {
            launcher.on_menu(window, at, |window, editor| {
                edit_menu::show(&self.hub, window, editor);
            });
            return;
        }
        let Some(card) = self.card_of(window) else { return };
        // The text box has the menu every text box has.
        match &card.editor {
            Some(editor) if at.is_none_or(|at| editor.contains(self.dip(at))) => {
                edit_menu::show(&self.hub, &card.window, editor);
                self.follow_editor(&card, editor);
            }
            _ => self.show_menu(Some(&card)),
        }
    }

    fn on_deactivated(&self, window: HWND) {
        if let Some(card) = self.card_of(window) {
            self.tell(&card, &Event::Flush);
            self.desktop.place(&card.window);
        } else if let Some(launcher) = self.launcher_of(window) {
            launcher.on_dismissed(window);
        }
    }

    fn on_wake_up(&self, window: HWND) {
        if window == self.hub.handle() {
            // The computer has a new network address.
            self.hub.start_timer(timer::WAKE, WAKE_MS);
        } else if let Some(card) = self.card_of(window) {
            self.tell(&card, &Event::Delivery);
        } else if let Some(taskbar) = self.clear_taskbar_of(window) {
            taskbar.on_wake_up();
        } else if let Some(launcher) = self.launcher_of(window) {
            launcher.on_wake_up();
        }
    }

    fn on_tray(&self, click: TrayClick) {
        match click {
            TrayClick::Left => Self::open_settings(),
            TrayClick::Right => self.show_menu(None),
        }
    }

    fn on_alt_space(&self) {
        let launcher = self.launcher.borrow().clone();
        if let Some(launcher) = launcher {
            launcher.on_alt_space();
        }
    }

    fn on_close(&self, window: HWND) {
        // A card is put away in the settings, not with Alt+F4.
        if let Some(launcher) = self.launcher_of(window) {
            launcher.on_dismissed(window);
        }
    }

    fn on_desktop_changed(&self) {
        if let Some(taskbar) = self.clear_taskbar() {
            taskbar.on_desktop_changed();
        }
    }

    fn on_foreground(&self) {
        self.sync_desktop();
        // The z-order is not always final at the instant the foreground
        // changes, so look once more a moment later.
        self.hub.start_timer(timer::DESKTOP_SETTLED, 250);
    }

    fn contents(&self, window: HWND) -> Vec<Node> {
        self.launcher_of(window)
            .map(|launcher| launcher.contents(window))
            .unwrap_or_default()
    }

    fn on_request(&self, window: HWND, node: u32, request: Request) {
        if let Some(launcher) = self.launcher_of(window) {
            launcher.on_request(window, node, request);
        }
    }

    fn on_news(&self, window: HWND, news: News) {
        // Every window is told, and once is enough.
        if window != self.hub.handle() {
            return;
        }
        match news {
            News::TaskbarCreated => {
                self.show_tray_icon();
                if let Some(taskbar) = self.clear_taskbar() {
                    taskbar.on_explorer_restarted();
                }
            }
            News::Environment => self.hub.start_timer(timer::ENVIRONMENT_SETTLED, 800),
            News::TimeSet => self.refresh(),
            News::Resumed => {
                self.refresh();
                self.hub.start_timer(timer::WAKE, WAKE_MS);
            }
            News::SessionEnds => self.save_all(),
        }
    }
}

/// An unreadable layout only costs the positions.
fn load_layout(state: &StateDir) -> Layout {
    match read_all_text(&state.file("layout.json")) {
        Ok(text) => Layout::from_json(&text.unwrap_or_default()).unwrap_or_else(|error| {
            log::error("layout", &error);
            Layout::default()
        }),
        Err(error) => {
            log::error("layout", &error);
            Layout::default()
        }
    }
}
