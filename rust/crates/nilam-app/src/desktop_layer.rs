//! Keeps the cards on the desktop: behind every app window, yet still in view
//! when the desktop itself is brought to the front.
//!
//! Parking a window at the back is enough for the first half and exactly wrong
//! for the second: Show Desktop raises the desktop window above every window
//! that cannot be minimised, and a card cannot be. So an invisible marker is
//! kept at the back and moved for no other reason. If the desktop is ever in
//! front of the marker, Show Desktop is on, and the cards are lifted for as long
//! as that lasts. The cards cannot serve as the test themselves: lifting them
//! would make it read "off" again.

use std::cell::Cell;

use windows::core::Result;

use crate::log;
use crate::platform::window::{ForegroundWatch, Window, desktop_is_above};

pub struct DesktopLayer {
    marker: Window,
    raised: Cell<bool>,
    /// Entering and leaving Show Desktop both change the foreground window.
    _watch: Option<ForegroundWatch>,
}

impl DesktopLayer {
    pub fn new() -> Result<Self> {
        let marker = Window::hidden("NilamMarker")?;
        marker.send_to_bottom();
        let watch = ForegroundWatch::start();
        if watch.is_none() {
            log::warn(
                "desktop",
                "could not watch for Show Desktop; the cards will lag it by up to three seconds",
            );
        }
        Ok(Self {
            marker,
            raised: Cell::new(false),
            _watch: watch,
        })
    }

    /// Puts every card where it belongs now. Also the safety net run every few
    /// seconds: Explorer restarts, wallpaper changes and display switches can
    /// all shuffle the z-order.
    pub fn sync<'a>(&self, cards: impl Iterator<Item = &'a Window>) {
        self.raised.set(desktop_is_above(&self.marker));
        cards.for_each(|card| self.place(card));
        if !self.raised.get() {
            self.marker.send_to_bottom();
        }
    }

    /// Returns one card to the layer after it was moved or clicked.
    pub fn place(&self, card: &Window) {
        if self.raised.get() {
            card.bring_to_top();
        } else {
            card.send_to_bottom();
        }
    }
}
