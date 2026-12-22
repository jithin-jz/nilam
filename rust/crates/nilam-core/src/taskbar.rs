//! When the clear taskbar is clear: whether a monitor shows nothing but its
//! desktop. And how often to try to get the helper into Explorer.

use std::time::Duration;

use crate::text::same_name;

/// What the rules look at. The caller has already left out windows that are
/// hidden, minimised or cloaked.
#[derive(Clone, Copy, Debug)]
pub struct WindowFacts<'a> {
    pub style: u32,
    pub ex_style: u32,
    pub width: i32,
    pub height: i32,
    pub class_name: &'a str,
}

const WS_CHILD: u32 = 0x4000_0000;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_APPWINDOW: u32 = 0x0004_0000;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

/// Part of the shell rather than something the user opened.
const SHELL_CLASSES: [&str; 8] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "NotifyIconOverflowWindow",
];

/// Whether a window means "the desktop is not all there is". Tool windows and
/// windows that never take focus do not count unless they ask for a taskbar
/// button, which is also what keeps Nilam's own cards from counting.
#[must_use]
pub fn counts_as_open(w: &WindowFacts) -> bool {
    let asks_for_button = w.ex_style & WS_EX_APPWINDOW != 0;
    w.style & WS_CHILD == 0
        && (asks_for_button || w.ex_style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) == 0)
        && w.width > 1
        && w.height > 1
        && !SHELL_CLASSES.contains(&w.class_name)
}

/// Start, Search and Task View. While one is in front, its taskbar goes back to
/// normal, whatever is behind it.
#[must_use]
pub fn is_shell_surface(class_name: &str, process_file: &str) -> bool {
    match class_name {
        "XamlExplorerHostIslandWindow" => true,
        "Windows.UI.Core.CoreWindow" => ["StartMenuExperienceHost.exe", "SearchHost.exe", "SearchApp.exe"]
            .iter()
            .any(|name| same_name(process_file, name)),
        _ => false,
    }
}

/// How long Explorer must have been running before the helper is loaded into it.
///
/// For the first while after Explorer starts, it does not let the helper in.
/// Measured on Windows 11: still refused 30 seconds after the start, accepted at
/// once a minute later. Waiting costs nothing, while trying too early uses up an
/// attempt.
pub const EXPLORER_SETTLES: Duration = Duration::from_secs(45);

/// What to do about a helper that is not running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    TryIn(Duration),
    GiveUp,
}

/// Remembers how loading the helper went, so that an Explorer it does not agree
/// with is left alone after a few attempts.
#[derive(Clone, Copy, Debug, Default)]
pub struct Attempts {
    failures: u32,
    quick_restarts: u32,
}

impl Attempts {
    pub fn succeeded(&mut self) {
        self.failures = 0;
    }

    pub fn failed(&mut self) -> Next {
        self.failures += 1;
        if self.failures >= 3 {
            Next::GiveUp
        } else {
            Next::TryIn(Duration::from_secs(20))
        }
    }

    /// Explorer restarted, and the helper went with it. That keeps happening
    /// soon after a load only if the helper is the reason.
    pub fn explorer_restarted(&mut self, since_load: Option<Duration>) -> Next {
        if since_load.is_some_and(|time| time < Duration::from_secs(60)) {
            self.quick_restarts += 1;
        } else {
            self.quick_restarts = 0;
        }
        if self.quick_restarts >= 2 {
            Next::GiveUp
        } else {
            Next::TryIn(Duration::from_secs(3))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_helper_that_does_not_start_is_given_up_after_three_attempts() {
        let again = Next::TryIn(Duration::from_secs(20));
        let mut attempts = Attempts::default();
        assert_eq!((attempts.failed(), attempts.failed()), (again, again));
        assert_eq!(attempts.failed(), Next::GiveUp);
        attempts.succeeded();
        assert_eq!(attempts.failed(), again, "one success starts over");
    }

    #[test]
    fn an_explorer_that_keeps_restarting_is_left_alone() {
        let again = Next::TryIn(Duration::from_secs(3));
        let (soon, late) = (Some(Duration::from_secs(59)), Some(Duration::from_secs(60)));
        let mut attempts = Attempts::default();
        assert_eq!(attempts.explorer_restarted(None), again);
        assert_eq!(attempts.explorer_restarted(soon), again);
        assert_eq!(attempts.explorer_restarted(late), again, "starts over");
        assert_eq!(attempts.explorer_restarted(soon), again);
        assert_eq!(attempts.explorer_restarted(soon), Next::GiveUp);
    }

    #[test]
    fn nilams_own_cards_do_not_count() {
        let card = WindowFacts {
            style: 0x9400_0000,
            ex_style: WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            width: 160,
            height: 160,
            class_name: "Nilam.Card",
        };
        assert!(!counts_as_open(&card));
        assert!(counts_as_open(&WindowFacts { ex_style: 0, ..card }));
    }
}
