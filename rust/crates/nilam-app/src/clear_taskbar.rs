//! The clear taskbar: see-through while the desktop is all there is to see, back
//! to normal as soon as a window, Start, Search or Task View is open.
//!
//! This half watches the windows and decides, for each monitor. The helper in
//! Explorer does the painting, and puts every taskbar back by itself when this
//! process ends, however it ends. None of this exists while the setting is off.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use nilam_core::taskbar::{Attempts, EXPLORER_SETTLES, Next};
use windows::core::Result;

use crate::log;
use crate::platform::background::Background;
use crate::platform::taskbar::{Agent, Bar, Helper, bars, busy_monitors, explorer_age};
use crate::platform::window::{DesktopWatch, Window};

mod timer {
    pub const SOON: usize = 1;
    pub const SAFETY_NET: usize = 2;
    pub const LOAD: usize = 3;
}

/// A burst of events, like an app opening several windows, is one look at them.
const SOON_MS: u32 = 50;
/// For what no event reported, and for a helper that went away.
const SAFETY_NET_MS: u32 = 3000;

pub struct ClearTaskbar {
    helper: Helper,
    /// What each taskbar was last told and did: true for clear.
    told: RefCell<HashMap<Bar, bool>>,
    look_is_due: Cell<bool>,
    loading: Loading,
    loaded: Background<std::result::Result<(), String>>,
    _watch: DesktopWatch,
    /// Never shown. Its timers and the helper's loader report here.
    window: Window,
}

#[derive(Default)]
struct Loading {
    attempts: Cell<Attempts>,
    /// The last one, whatever came of it.
    started: Cell<Option<Instant>>,
    is_running: Cell<bool>,
    is_planned: Cell<bool>,
    given_up: Cell<bool>,
}

impl ClearTaskbar {
    pub fn start(helper: Helper) -> Result<Self> {
        let window = Window::hidden("NilamTaskbar")?;
        let watch = DesktopWatch::start();
        if !watch.sees_everything() {
            log::warn(
                "taskbar",
                "some window events could not be watched; the taskbar may lag by up to three seconds",
            );
        }
        window.start_timer(timer::SAFETY_NET, SAFETY_NET_MS);
        log::info("taskbar", "clear taskbar on");
        Ok(Self {
            helper,
            told: RefCell::default(),
            look_is_due: Cell::new(false),
            loading: Loading::default(),
            loaded: Background::new(&window),
            _watch: watch,
            window,
        })
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn on_timer(&self, id: usize) {
        match id {
            timer::SOON => {
                self.window.stop_timer(id);
                self.look_is_due.set(false);
                self.look(false);
            }
            timer::SAFETY_NET => self.look(false),
            timer::LOAD => {
                self.window.stop_timer(id);
                self.loading.is_planned.set(false);
                self.load();
            }
            _ => {}
        }
    }

    pub fn on_desktop_changed(&self) {
        // Not started over by every event, or a long drag would put it off.
        if !self.look_is_due.replace(true) {
            self.window.start_timer(timer::SOON, SOON_MS);
        }
    }

    /// Tells every taskbar what it was told before. A display change may rebuild
    /// one inside a window that stays, and it then starts out as Windows wants.
    pub fn refresh(&self) {
        self.look(true);
    }

    /// Looks at the windows, and tells the taskbars whose monitor changed. All of
    /// them with `again`.
    fn look(&self, again: bool) {
        let Some(agent) = Agent::find() else {
            self.told.take();
            if !self.loading.is_running.get() && !self.loading.is_planned.get() {
                self.load();
            }
            return;
        };
        let bars = bars();
        let busy = busy_monitors(&bars);
        let before = self.told.take();
        let told = bars.into_iter().filter_map(|bar| {
            let clear = bar.is_on_empty_desktop(&busy);
            let known = !again && before.get(&bar) == Some(&clear);
            // One that did not do it is told again on the next look.
            (known || agent.set(bar, clear, &self.window)).then_some((bar, clear))
        });
        let told = told.collect();
        self.told.replace(told);
    }

    // ---- getting the helper into Explorer -----------------------------------

    /// The helper went when Explorer did.
    pub fn on_explorer_restarted(&self) {
        self.told.take();
        let since_load = self.loading.started.get().map(|at| at.elapsed());
        let next = self.attempt(|attempts| attempts.explorer_restarted(since_load));
        self.go_on(
            next,
            "Explorer restarted twice within a minute of loading the taskbar agent",
        );
    }

    fn load(&self) {
        if self.loading.is_running.get() || self.loading.given_up.get() {
            return;
        }
        if Agent::find().is_some() {
            self.look(true);
            return;
        }
        let age = explorer_age();
        if age < EXPLORER_SETTLES {
            self.load_in(EXPLORER_SETTLES.saturating_sub(age));
            return;
        }
        self.loading.is_running.set(true);
        self.loading.started.set(Some(Instant::now()));
        let helper = self.helper.clone();
        self.loaded.run(move || helper.load());
    }

    pub fn on_wake_up(&self) {
        while let Some(result) = self.loaded.next() {
            self.loading.is_running.set(false);
            match result {
                Ok(()) => {
                    self.attempt(Attempts::succeeded);
                    log::info("taskbar", "the taskbar agent is running in Explorer");
                    self.look(true);
                }
                Err(why) => {
                    let next = self.attempt(Attempts::failed);
                    if next != Next::GiveUp {
                        log::warn("taskbar", &format!("{why}; trying again shortly"));
                    }
                    self.go_on(next, &format!("{why}, three times"));
                }
            }
        }
    }

    fn attempt<T>(&self, change: impl FnOnce(&mut Attempts) -> T) -> T {
        let mut attempts = self.loading.attempts.get();
        let result = change(&mut attempts);
        self.loading.attempts.set(attempts);
        result
    }

    fn go_on(&self, next: Next, why_not: &str) {
        match next {
            Next::TryIn(delay) => self.load_in(delay),
            Next::GiveUp => {
                self.loading.given_up.set(true);
                self.window.stop_timer(timer::LOAD);
                self.loading.is_planned.set(false);
                log::warn(
                    "taskbar",
                    &format!("{why_not}; the clear taskbar is off until Nilam starts again"),
                );
            }
        }
    }

    fn load_in(&self, delay: Duration) {
        if !self.loading.given_up.get() {
            self.loading.is_planned.set(true);
            let delay = u32::try_from(delay.as_millis()).unwrap_or(u32::MAX);
            self.window.start_timer(timer::LOAD, delay);
        }
    }
}

impl Drop for ClearTaskbar {
    /// Puts the taskbars back now, rather than when the helper notices.
    fn drop(&mut self) {
        if let Some(agent) = Agent::find() {
            agent.restore_all(&self.window);
        }
        log::info("taskbar", "clear taskbar off");
    }
}
