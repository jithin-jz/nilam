//! Changes the brightness of displays without holding up the window.
//!
//! Dragging a slider makes far more changes than a monitor can take. Were they
//! all to be made, one after the other, the screen would crawl through old values
//! long after the drag. So only the latest one for each display counts.

use std::io;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{Builder, JoinHandle};

use super::form::Screen;
use crate::log;
use crate::platform::monitors;

type Change = (usize, i32);

/// A thread that has the displays, for as long as the window is open.
pub struct Dimmer {
    changes: Sender<Change>,
    thread: JoinHandle<()>,
}

impl Dimmer {
    /// `found` is told of the displays, which takes a moment.
    pub fn start(found: impl FnOnce(Vec<Screen>) + Send + 'static) -> io::Result<Self> {
        let (changes, asked) = channel();
        let thread = Builder::new().name("displays".to_owned()).spawn(move || {
            let displays = monitors::find();
            let screen = |d: &monitors::Display| Screen::new(d.name.clone(), d.detail.clone(), d.percent);
            found(displays.iter().map(screen).collect());
            latest_of(&asked, |(index, percent)| {
                let Some(display) = displays.get(index) else {
                    return;
                };
                if let Err(error) = display.set(percent) {
                    log::warn("brightness", &format!("could not set {}: {error}", display.name));
                }
            });
        })?;
        Ok(Self { changes, thread })
    }

    pub fn set(&self, display: usize, percent: i32) {
        // The thread is there for as long as anyone can ask it for something.
        let _ = self.changes.send((display, percent));
    }

    /// Returns once every display is as it was last asked to be.
    pub fn finish(self) {
        drop(self.changes);
        let _ = self.thread.join();
    }
}

/// Makes changes until nobody can ask for more.
fn latest_of(asked: &Receiver<Change>, mut make: impl FnMut(Change)) {
    let mut waiting: Vec<Change> = Vec::new();
    loop {
        if waiting.is_empty() {
            let Ok(change) = asked.recv() else { return };
            waiting.push(change);
        }
        for change in asked.try_iter() {
            match waiting.iter_mut().find(|(display, _)| *display == change.0) {
                Some(older) => *older = change,
                None => waiting.push(change),
            }
        }
        make(waiting.remove(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_latest_change_of_each_display_is_made() {
        let (changes, asked) = channel();
        changes.send((0, 10)).unwrap();
        let mut changes = Some(changes);
        let mut made = Vec::new();
        latest_of(&asked, |change| {
            // While the first one is being made, the user goes on dragging.
            if let Some(changes) = changes.take() {
                for change in [(0, 11), (1, 50), (0, 12), (1, 40), (0, 13)] {
                    changes.send(change).unwrap();
                }
            }
            made.push(change);
        });
        assert_eq!(made, [(0, 10), (0, 13), (1, 40)]);
    }
}
