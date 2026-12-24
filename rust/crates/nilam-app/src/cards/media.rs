//! Now playing: title, artist, cover, buttons, and a wave that shows how far the
//! track has come and can be dragged to another place in it.

use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::time::Instant;

use nilam_core::layout::CardId;
use nilam_core::playback::{PlaybackClock, PlaybackState};
use nilam_core::settings::Settings;
use windows::core::{Error, Result};
use windows_numerics::Vector2;

use super::photos::Photos;
use super::{At, BODY, Card, Context, Event, LABEL, LEFT, TOP, icon, panel, room, size, text};
use crate::log;
use crate::platform::background::Background;
use crate::platform::canvas::{Area, Canvas, Color, Font, Ink, Weight};
use crate::platform::display;
use crate::platform::imaging::Picture;
use crate::platform::media::{self, Art, Command, Monitor, Snapshot, Timeline};
use crate::platform::shell::{self, MediaKey};
use crate::platform::window::{Cursor, Pointer, Window};
use crate::settings::default_pictures;
use crate::theme::{ACCENT, TEXT, Theme, WHITE};

const TITLE: Font = text(14.0, Weight::Regular);
const GLYPH: Font = icon(16.0);
const TITLE_TOP: f32 = 36.0;
const ARTIST_TOP: f32 = 56.0;

/// As far from the top of the card as from its side.
const TILE_AREA: Area = Area::new(LEFT, LEFT, TILE, TILE);
const TILE: f32 = 96.0;
const TILE_CORNER: f32 = 8.0;
const TILE_COLOR: Color = Color::argb(0x14ff_ffff);
/// Where the texts beside the tile start.
const TEXT_LEFT: f32 = LEFT + TILE + 16.0;

const BUTTON: (f32, f32) = (40.0, 32.0);
const BUTTON_CORNER: f32 = 8.0;
/// They end where the tile does, and the first symbol starts where the texts do.
const BUTTONS_TOP: f32 = LEFT + TILE - BUTTON.1;
const BUTTONS_LEFT: f32 = TEXT_LEFT - (BUTTON.0 - GLYPH.size) / 2.0;
const HOVERED: Color = Color::argb(0x26ff_ffff);
const PRESSED: Color = Color::argb(0x40ff_ffff);

mod timer {
    pub const POLL: usize = 1;
    pub const WAVE: usize = 2;
    pub const PHOTO: usize = 3;
    pub const POLL_SOON: usize = 4;
    pub const BARS: usize = 5;
}

/// What came back from the background.
enum Done {
    Polled(Monitor, Snapshot, Option<Error>),
    Photo(Photos, Option<Picture>),
    /// The key to press instead, if the player did not take the command.
    Sent(Command, Result<bool>),
}

/// What the square on the left shows.
enum Tile {
    Empty,
    /// Dancing bars, for a track without a cover.
    Bars,
    Picture(Picture),
}

const BAR_HEIGHT: f32 = 36.0;
const BAR_STEP: f32 = 12.0;

/// A smaller step along the wave than this is not visible, on any screen.
const VISIBLE: f64 = 0.0005;

#[expect(
    clippy::struct_excessive_bools,
    reason = "four facts that do not depend on each other"
)]
pub struct Media {
    title: String,
    artist: String,
    tile: Tile,
    playing: bool,
    can_seek: bool,
    timeline: Option<Timeline>,
    track: String,
    /// No player: the tile shows the user's photos.
    idle: bool,
    clock: PlaybackClock,
    /// How far the lit part of the wave reaches, 0 to 1.
    progress: f64,
    /// Where the mouse holds the wave.
    scrubbing: Option<f64>,
    hovered: Option<usize>,
    pressed: Option<usize>,
    /// Where the buttons were drawn last.
    buttons: Cell<[Area; 3]>,
    /// Away while a poll or a decode is under way, so neither can pile up.
    monitor: Option<Monitor>,
    photos: Option<Photos>,
    background: Background<Done>,
    started: Instant,
    bars_running: bool,
}

impl Media {
    pub fn new(settings: &Settings, window: &Window, scale: f32) -> Self {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a few hundred"
        )]
        let side = (TILE * scale).round() as u32;
        window.start_timer(timer::POLL, 2000);
        window.start_timer(timer::WAVE, 1000);
        window.start_timer(timer::PHOTO, 20_000);
        let folder = settings.idle_photos.then(|| photo_folder(settings)).flatten();
        Self {
            title: String::new(),
            artist: String::new(),
            tile: Tile::Bars,
            playing: false,
            can_seek: false,
            timeline: None,
            track: String::new(),
            idle: false,
            clock: PlaybackClock::default(),
            progress: 0.0,
            scrubbing: None,
            hovered: None,
            pressed: None,
            buttons: Cell::default(),
            monitor: Some(Monitor::new(side)),
            photos: folder.map(|folder| Photos::new(folder, side)),
            background: Background::new(window),
            started: Instant::now(),
            bars_running: false,
        }
    }

    // ---- the player ---------------------------------------------------------

    fn poll(&mut self) {
        // A player that does not answer must not get a queue of questions.
        if let Some(mut monitor) = self.monitor.take() {
            self.background.run(move || {
                let (snapshot, error) = monitor.read();
                Done::Polled(monitor, snapshot, error)
            });
        }
    }

    fn send(&self, command: Command) {
        self.background
            .run(move || Done::Sent(command, media::send(command)));
    }

    fn done(&mut self, done: Done, cx: &mut Context) {
        match done {
            Done::Polled(monitor, snapshot, error) => {
                self.monitor = Some(monitor);
                if let Some(error) = error {
                    log::warn("media", &error.to_string());
                }
                self.apply(snapshot, cx);
            }
            Done::Photo(photos, picture) => {
                self.photos = Some(photos);
                // A track may have started while this one was decoded. With
                // nothing usable in the folder, what is there stays.
                if let (true, Some(picture)) = (self.idle, picture) {
                    self.tile = Tile::Picture(picture);
                    cx.repaint = true;
                }
            }
            Done::Sent(command, result) => {
                let accepted = result.unwrap_or_else(|error| {
                    log::warn("media", &error.to_string());
                    false
                });
                let key = match command {
                    Command::Previous => MediaKey::Previous,
                    Command::TogglePlay => MediaKey::PlayPause,
                    Command::Next => MediaKey::Next,
                    Command::Seek(_) => return,
                };
                // Nobody to ask: a media key may wake a player that went quiet.
                if !accepted {
                    shell::press(key);
                }
                // So that the button answers the click, not the next poll.
                cx.window.start_timer(timer::POLL_SOON, 350);
            }
        }
    }

    fn apply(&mut self, snapshot: Snapshot, cx: &mut Context) {
        let before = (self.playing, self.title.clone(), self.artist.clone());
        self.playing = snapshot.playing;
        self.can_seek = snapshot.can_seek;
        self.timeline = snapshot.timeline;
        self.track = snapshot.track;
        if snapshot.has_session {
            if std::mem::take(&mut self.idle) {
                // The photo would pass for the new track's cover.
                self.tile = Tile::Bars;
                cx.repaint = true;
            }
            self.title = snapshot.title.unwrap_or(std::mem::take(&mut self.title));
            self.artist = snapshot.artist.unwrap_or(std::mem::take(&mut self.artist));
            match snapshot.art {
                Art::Unchanged => {}
                Art::None => {
                    self.tile = Tile::Bars;
                    cx.repaint = true;
                }
                Art::New(picture) => {
                    self.tile = Tile::Picture(picture);
                    cx.repaint = true;
                }
            }
        } else {
            self.title.clear();
            self.artist.clear();
            // Once, on the way in: every poll would wipe the photo.
            if !std::mem::replace(&mut self.idle, true) {
                self.tile = Tile::Empty;
                cx.repaint = true;
                self.next_photo();
            }
        }
        cx.repaint |= before != (self.playing, self.title.clone(), self.artist.clone());
        self.update_wave(cx);
        self.run_bars(cx);
    }

    fn next_photo(&mut self) {
        if let Some(mut photos) = self.photos.take() {
            self.background.run(move || {
                let picture = photos.next();
                Done::Photo(photos, picture)
            });
        }
    }

    // ---- the wave -----------------------------------------------------------

    fn update_wave(&mut self, cx: &mut Context) {
        let now = display::ticks();
        let progress = if let Some(at) = self.scrubbing {
            // The mouse has the wave: showing the player's place would fight it.
            self.clock.touch(now);
            at
        } else {
            let line = self.timeline;
            self.clock.advance(
                now,
                &PlaybackState {
                    has_timeline: line.is_some(),
                    duration: line.map_or(0.0, |line| line.duration),
                    position: line.map_or(0.0, |line| line.position),
                    position_at: line.map_or(now, |line| line.at),
                    playing: self.playing,
                    track: &self.track,
                },
            )
        };
        if (self.progress - progress).abs() > VISIBLE || (progress == 0.0 && self.progress != 0.0) {
            self.progress = progress;
            cx.repaint_part = Some(wave::HIT);
        }
    }

    fn can_scrub(&self) -> bool {
        self.can_seek && self.timeline.is_some_and(|line| line.duration > 0.0)
    }

    // ---- the mouse ----------------------------------------------------------

    fn button_at(&self, at: At) -> Option<usize> {
        self.buttons.get().iter().position(|button| button.contains(at))
    }

    fn pointer(&mut self, pointer: Pointer<At>, cx: &mut Context) {
        let before = (self.hovered, self.pressed);
        match pointer {
            Pointer::Press(at) => {
                self.hovered = self.button_at(at);
                self.pressed = self.hovered;
                if wave::HIT.contains(at) {
                    // Handled even when there is nothing to seek in, so that a
                    // miss does not pick up the card.
                    cx.handled = true;
                    if self.can_scrub() {
                        self.scrubbing = Some(wave::fraction(at));
                        self.update_wave(cx);
                    }
                } else if self.pressed.is_some() {
                    cx.handled = true;
                }
            }
            Pointer::Move(at) => {
                if self.scrubbing.is_some() {
                    self.scrubbing = Some(wave::fraction(at));
                    self.update_wave(cx);
                }
                self.hovered = self.button_at(at);
            }
            Pointer::Release(at) => {
                self.hovered = self.button_at(at);
                if let Some(fraction) = self.scrubbing.take() {
                    self.seek(fraction, cx);
                }
                if let Some(pressed) = self.pressed.take() {
                    // Let go somewhere else, it was not a click.
                    if self.hovered == Some(pressed) {
                        self.send([Command::Previous, Command::TogglePlay, Command::Next][pressed]);
                    }
                }
            }
            Pointer::Leave => self.hovered = None,
            Pointer::Lost => {
                self.scrubbing = None;
                self.pressed = None;
            }
        }
        // The buttons show both.
        cx.repaint |= before != (self.hovered, self.pressed);
    }

    /// Once, when the wave is let go: players handle a stream of seeks badly.
    fn seek(&mut self, fraction: f64, cx: &mut Context) {
        let Some(line) = self.timeline else { return };
        let target = line.duration * fraction;
        // Stay there, rather than jump back until the player has caught up.
        self.clock.seek_to(target);
        self.update_wave(cx);
        self.send(Command::Seek(target));
    }

    // ---- the bars -----------------------------------------------------------

    /// The bars dance while a track without a cover plays, and rest otherwise.
    fn run_bars(&mut self, cx: &mut Context) {
        /// Fifteen a second. The card is painted by the processor, and bars do
        /// not get better by more.
        const FRAME_MS: u32 = 66;
        let dance = self.dancing();
        if std::mem::replace(&mut self.bars_running, dance) == dance {
            return;
        }
        if dance {
            cx.window.start_timer(timer::BARS, FRAME_MS);
        } else {
            cx.window.stop_timer(timer::BARS);
        }
    }

    fn dancing(&self) -> bool {
        self.playing && matches!(self.tile, Tile::Bars)
    }

    /// What the texts are about.
    fn heading(&self) -> &'static str {
        match (self.playing, self.title.is_empty()) {
            (true, _) => "Now playing",
            (false, false) => "Paused",
            (false, true) => "Nothing playing",
        }
    }

    fn paint_bars(&self, canvas: &Canvas) -> Result<()> {
        /// Seconds up or down, and how high. The times are no multiples of one
        /// another: bars that fall into step give a fake away.
        const BARS: [(f32, f32); 4] = [(0.62, 0.85), (0.47, 1.00), (0.73, 0.62), (0.55, 0.92)];
        const REST: f32 = 0.28;
        const WIDTH: f32 = 6.0;
        let seconds = self.started.elapsed().as_secs_f32();
        let area = bars_area();
        let bottom = area.top + area.height;
        let mut x = area.left + (BAR_STEP - WIDTH) / 2.0;
        for (period, peak) in BARS {
            let ease = if self.dancing() {
                (1.0 - (PI * seconds / period).cos()) / 2.0
            } else {
                0.0
            };
            let scale = REST + (peak - REST) * ease;
            let bar = Area::new(x, bottom - BAR_HEIGHT * scale, WIDTH, BAR_HEIGHT * scale);
            canvas.fill_oval_corners(bar, (WIDTH / 2.0, WIDTH / 2.0 * scale), ACCENT)?;
            x += BAR_STEP;
        }
        Ok(())
    }

    fn paint_buttons(&self, canvas: &Canvas) -> Result<()> {
        const PREVIOUS: &str = "\u{e892}";
        const PLAY: &str = "\u{e768}";
        const PAUSE: &str = "\u{e769}";
        const NEXT: &str = "\u{e893}";
        let glyphs = [PREVIOUS, if self.playing { PAUSE } else { PLAY }, NEXT];
        let mut areas = [Area::default(); 3];
        let mut x = BUTTONS_LEFT;
        for (index, glyph) in glyphs.into_iter().enumerate() {
            let area = Area::new(x, BUTTONS_TOP, BUTTON.0, BUTTON.1);
            let over = self.hovered == Some(index);
            match self.pressed {
                Some(pressed) if pressed == index && over => {
                    canvas.fill_rounded(area, BUTTON_CORNER, PRESSED)?;
                }
                None if over => canvas.fill_rounded(area, BUTTON_CORNER, HOVERED)?,
                _ => {}
            }
            let line = canvas.line(glyph, GLYPH)?;
            let (dx, dy) = ((area.width - line.width) / 2.0, (area.height - line.height) / 2.0);
            canvas.draw(&line, area.left + dx, area.top + dy, TEXT)?;
            areas[index] = area;
            x += BUTTON.0;
        }
        self.buttons.set(areas);
        Ok(())
    }
}

/// The parts that are painted on their own.
#[cfg(test)]
pub(super) fn parts() -> [Area; 2] {
    [bars_area(), wave::HIT]
}

/// All the bars together, in the middle of the tile.
fn bars_area() -> Area {
    let (tile, width) = (TILE_AREA, 4.0 * BAR_STEP);
    Area::new(
        tile.left + (TILE - width) / 2.0,
        tile.top + (TILE - BAR_HEIGHT) / 2.0,
        width,
        BAR_HEIGHT,
    )
}

/// `%NAME%` in the setting means what it means everywhere in Windows.
fn photo_folder(settings: &Settings) -> Option<PathBuf> {
    let chosen = settings.photo_folder.trim();
    if chosen.is_empty() {
        default_pictures()
    } else {
        Some(Path::new(&shell::expand(chosen)).to_owned())
    }
}

mod wave {
    use super::{ACCENT, Area, At, Canvas, Color, Ink, LEFT, Result, TAU, Vector2, WHITE};

    const TOP: f32 = 126.0;
    const WIDTH: f32 = 300.0;
    const HEIGHT: f32 = 20.0;
    pub const HIT: Area = Area::new(LEFT, TOP, WIDTH, HEIGHT);

    const AMPLITUDE: f32 = 5.0;
    const CYCLES: f32 = 7.0;
    const STROKE: f32 = 2.0;
    const DIM: Color = Color::argb(0x33ff_ffff);

    pub fn fraction((x, _): At) -> f64 {
        f64::from((x - LEFT) / WIDTH).clamp(0.0, 1.0)
    }

    /// A dim wave for the whole track, and a lit one over it up to `progress`. That
    /// starts out white and turns blue on the way to the end of the track.
    pub fn paint(canvas: &Canvas, progress: f64) -> Result<()> {
        const STEPS: u16 = 150;
        /// Its round ends are within the room for it.
        const LENGTH: f32 = WIDTH - STROKE;
        let at = |step: u16| {
            let way = f32::from(step) / f32::from(STEPS);
            Vector2 {
                x: LEFT + STROKE / 2.0 + LENGTH * way,
                y: TOP + HEIGHT / 2.0 + AMPLITUDE * (TAU * CYCLES * way).sin(),
            }
        };
        let points: Vec<Vector2> = (1..=STEPS).map(at).collect();
        canvas.path(at(0), &points, STROKE, Ink::Solid(DIM))?;
        #[expect(clippy::cast_possible_truncation, reason = "0 to 1")]
        let lit = WIDTH * progress as f32;
        if lit <= 0.0 {
            return Ok(());
        }
        let ink = Ink::Across {
            from: WHITE,
            to: ACCENT,
            left: LEFT,
            right: LEFT + WIDTH,
        };
        let revealed = Area { width: lit, ..HIT };
        canvas.clipped(revealed, |canvas| canvas.path(at(0), &points, STROKE, ink))
    }
}

impl Card for Media {
    fn handle(&mut self, event: &Event, cx: &mut Context) {
        match event {
            Event::Shown | Event::Timer(timer::POLL) => self.poll(),
            Event::Timer(timer::POLL_SOON) => {
                cx.window.stop_timer(timer::POLL_SOON);
                self.poll();
            }
            Event::Timer(timer::WAVE) => self.update_wave(cx),
            Event::Timer(timer::PHOTO) if self.idle => self.next_photo(),
            Event::Timer(timer::BARS) => cx.repaint_part = Some(bars_area()),
            Event::Delivery => {
                while let Some(done) = self.background.next() {
                    self.done(done, cx);
                }
            }
            Event::Pointer(pointer) => self.pointer(*pointer, cx),
            _ => {}
        }
    }

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()> {
        panel(canvas, CardId::Media, theme)?;
        if canvas.shows(wave::HIT) {
            wave::paint(canvas, self.progress)?;
        }
        let tile = TILE_AREA;
        match &self.tile {
            _ if !canvas.shows(tile) => {}
            Tile::Picture(picture) => canvas.picture(picture, tile, TILE_CORNER)?,
            empty => {
                canvas.fill_rounded(tile, TILE_CORNER, TILE_COLOR)?;
                if matches!(empty, Tile::Bars) {
                    self.paint_bars(canvas)?;
                }
            }
        }

        let beside = size(CardId::Media).0 - TEXT_LEFT;
        if !canvas.shows(Area::new(TEXT_LEFT, 0.0, beside, wave::HIT.top)) {
            return Ok(());
        }
        let width = LEFT + room(CardId::Media) - TEXT_LEFT;
        for (text, font, color, top) in [
            (self.heading(), LABEL, theme.caption, TOP),
            (&self.title, TITLE, TEXT, TITLE_TOP),
            (&self.artist, BODY, theme.caption, ARTIST_TOP),
        ] {
            canvas.draw(&canvas.line_within(text, font, width)?, TEXT_LEFT, top, color)?;
        }
        self.paint_buttons(canvas)
    }

    fn description(&self) -> String {
        if self.title.is_empty() {
            return "Now playing: nothing".to_owned();
        }
        format!("{}: {}, {}", self.heading(), self.title, self.artist)
    }

    fn cursor(&self, at: At) -> Cursor {
        if self.button_at(at).is_some() || (self.can_scrub() && wave::HIT.contains(at)) {
            Cursor::Hand
        } else {
            Cursor::Arrow
        }
    }
}

#[cfg(test)]
impl Media {
    pub fn sample(window: &Window, title: &str, artist: &str, progress: f64, art: Option<Picture>) -> Self {
        let mut card = Self::new(&Settings::default(), window, 1.5);
        title.clone_into(&mut card.title);
        artist.clone_into(&mut card.artist);
        card.progress = progress;
        // Playing, but for the bars, which would be somewhere else every time.
        card.playing = art.is_some();
        card.tile = art.map_or(Tile::Bars, Tile::Picture);
        card
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a move of the mouse has painted again: everything, a part, nothing.
    fn told(card: &mut Media, window: &Window, pointer: Pointer<At>) -> (bool, Option<Area>) {
        let settings = Settings::default();
        let mut cx = Context::new(&settings, window);
        card.handle(&Event::Pointer(pointer), &mut cx);
        (cx.repaint, cx.repaint_part)
    }

    #[test]
    fn the_mouse_repaints_what_it_changes() {
        let window = Window::card("media test", false).unwrap();
        let mut card = Media::sample(&window, "Hey Jude", "The Beatles", 0.0, None);
        card.can_seek = true;
        card.timeline = Some(Timeline {
            position: 0.0,
            duration: 100.0,
            at: display::ticks(),
        });
        let button = Area::new(165.0, 97.0, BUTTON.0, BUTTON.1);
        card.buttons.set([Area::default(), button, Area::default()]);
        let (on, wave) = ((187.0, 112.0), (60.0, 140.0));

        assert_eq!(told(&mut card, &window, Pointer::Move(on)), (true, None));
        assert_eq!(told(&mut card, &window, Pointer::Move(on)), (false, None));
        // From the button straight to the wave: the button has to let go.
        assert_eq!(
            told(&mut card, &window, Pointer::Press(wave)),
            (true, Some(wave::HIT))
        );
        let along = Pointer::Move((168.0, 140.0));
        assert_eq!(told(&mut card, &window, along), (false, Some(wave::HIT)));
        assert_eq!(told(&mut card, &window, Pointer::Lost), (false, None));
        assert_eq!(told(&mut card, &window, Pointer::Leave), (false, None));
        assert_eq!(card.scrubbing, None);
    }
}
