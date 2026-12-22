//! The media card's own playback clock.

/// A moment in 100-nanosecond steps, the unit Windows and .NET both count in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ticks(pub i64);

impl Ticks {
    pub const PER_MILLISECOND: i64 = 10_000;
    pub const PER_SECOND: i64 = 1000 * Self::PER_MILLISECOND;
    pub const PER_MINUTE: i64 = 60 * Self::PER_SECOND;
    const SECONDS_PER_TICK: f64 = 1.0 / 10_000_000.0;

    #[expect(
        clippy::cast_precision_loss,
        reason = "the original computes elapsed time in doubles too"
    )]
    fn seconds_since(self, earlier: Self) -> f64 {
        (self.0 - earlier.0) as f64 * Self::SECONDS_PER_TICK
    }
}

/// A reported position further off than this, in seconds, was moved by the
/// player or the user.
const MOVED: f64 = 0.75;

/// What the media session reported on the last poll.
#[derive(Clone, Debug)]
pub struct PlaybackState<'a> {
    pub has_timeline: bool,
    pub duration: f64,
    pub position: f64,
    /// When the player stamped `position`.
    pub position_at: Ticks,
    pub playing: bool,
    pub track: &'a str,
}

/// Elapsed time in the current track.
///
/// A player is allowed to report a position once and never refresh it: Spotify
/// stamps 0 at track start and leaves it there for the whole track. So the time
/// is accumulated here, advancing only while playing, and the player is believed
/// whenever the position it reports moves.
#[derive(Debug)]
pub struct PlaybackClock {
    track: String,
    seconds: f64,
    anchor: f64,
    last_tick: Option<Ticks>,
}

impl Default for PlaybackClock {
    fn default() -> Self {
        Self {
            track: String::new(),
            seconds: 0.0,
            anchor: -1.0,
            last_tick: None,
        }
    }
}

impl PlaybackClock {
    /// Elapsed seconds as this clock currently believes them.
    #[must_use]
    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    /// Advances to `now` and returns progress through the track, 0 to 1. Zero
    /// when the player reports no usable timeline.
    pub fn advance(&mut self, now: Ticks, state: &PlaybackState) -> f64 {
        let last = self.last_tick.replace(now);
        if !state.has_timeline || state.duration <= 0.0 {
            self.track.clear();
            self.anchor = -1.0;
            self.seconds = 0.0;
            return 0.0;
        }

        if state.track != self.track || (state.position - self.anchor).abs() > MOVED {
            state.track.clone_into(&mut self.track);
            self.anchor = state.position;
            let drift = now.seconds_since(state.position_at).max(0.0);
            self.seconds = state.position + if state.playing { drift } else { 0.0 };
        } else if let (true, Some(last)) = (state.playing, last) {
            // Advancing only while playing is what makes a pause hold the wave
            // still rather than collapse or race ahead.
            self.seconds += now.seconds_since(last);
        }

        if self.seconds < 0.0 {
            self.seconds = 0.0;
        }
        if self.seconds > state.duration {
            self.seconds = state.duration;
        }
        self.seconds / state.duration
    }

    /// Marks time as seen without advancing, so the seconds spent scrubbing are
    /// not added on release.
    pub fn touch(&mut self, now: Ticks) {
        self.last_tick = Some(now);
    }

    /// Holds a requested position until the player reports where it landed.
    pub fn seek_to(&mut self, seconds: f64) {
        self.seconds = if seconds < 0.0 { 0.0 } else { seconds };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn at(seconds: i64) -> Ticks {
        Ticks(seconds * 10_000_000)
    }

    fn spotify(playing: bool) -> PlaybackState<'static> {
        PlaybackState {
            has_timeline: true,
            duration: 200.0,
            position: 0.0,
            position_at: at(0),
            playing,
            track: "x",
        }
    }

    #[test]
    fn a_pause_holds_the_wave_still() {
        let mut clock = PlaybackClock::default();
        clock.advance(at(0), &spotify(true));
        clock.advance(at(10), &spotify(true));
        clock.advance(at(60), &spotify(false));
        assert!((clock.seconds() - 10.0).abs() < 1e-9);
    }

    #[test]
    fn time_spent_scrubbing_is_not_added() {
        let mut clock = PlaybackClock::default();
        clock.advance(at(0), &spotify(true));
        clock.touch(at(30));
        clock.advance(at(31), &spotify(true));
        assert!((clock.seconds() - 1.0).abs() < 1e-9);
    }
}
