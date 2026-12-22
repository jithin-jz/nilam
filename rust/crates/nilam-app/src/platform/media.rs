//! The system media transport controls: what the Windows volume flyout shows
//! and drives, so it works for any player that reports to Windows.
//!
//! Every call here may wait for a player, so none belongs on the window thread.
#![expect(unsafe_code, reason = "reading a WinRT buffer")]

use nilam_core::playback::Ticks;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as SessionManager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{Buffer, InputStreamOptions};
use windows::Win32::System::WinRT::IBufferByteAccess;
use windows::core::{Interface as _, Result};

use super::display;
use super::imaging::{self, Picture, Source};

const MAX_ART_BYTES: u64 = 8 * 1024 * 1024;

/// Browsers publish their own icon the instant playback starts and the real
/// cover a beat later. So the art is read again for a while after a track
/// change, and then left alone: a long track costs a handful of reads.
const ART_SETTLES_FOR: i64 = 16 * Ticks::PER_SECOND;

/// What the media card shows. The default is "no player".
#[derive(Default)]
pub struct Snapshot {
    pub has_session: bool,
    /// `None` when the player did not say; what was shown then stays.
    pub title: Option<String>,
    pub artist: Option<String>,
    /// Tells one track from the next.
    pub track: String,
    pub playing: bool,
    /// Not every player accepts being told where to continue.
    pub can_seek: bool,
    pub timeline: Option<Timeline>,
    pub art: Art,
}

/// In seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Timeline {
    pub position: f64,
    pub duration: f64,
    /// When the player reported the position, which it does only now and then.
    pub at: Ticks,
}

#[derive(Default)]
pub enum Art {
    /// The same as last time.
    #[default]
    Unchanged,
    /// This track has none.
    None,
    New(Picture),
}

/// What was last said about the cover of a track.
#[derive(PartialEq)]
enum Sent {
    Nothing,
    NoCover,
    /// The hash of its file.
    Cover(u64),
}

/// Reads the current player, and remembers enough to send a cover only once.
pub struct Monitor {
    manager: Option<SessionManager>,
    /// The size covers are wanted at, in pixels.
    art_side: u32,
    track: String,
    art_sent: Sent,
    art_settles: Ticks,
    failing: bool,
}

impl Monitor {
    pub fn new(art_side: u32) -> Self {
        Self {
            manager: None,
            art_side,
            track: String::new(),
            art_sent: Sent::Nothing,
            art_settles: Ticks(0),
            failing: false,
        }
    }

    /// Whatever could be read, and an error to log if this is the first of a run.
    pub fn read(&mut self) -> (Snapshot, Option<windows::core::Error>) {
        let mut snapshot = Snapshot::default();
        match self.fill(&mut snapshot) {
            Ok(()) => {
                self.failing = false;
                (snapshot, None)
            }
            Err(error) => {
                // A player that closes in the middle of a call takes the manager
                // with it; the next poll makes a new one. The track is forgotten
                // too: the card may show its idle picture now, and would not be
                // sent this cover again.
                self.manager = None;
                self.track.clear();
                let first = !std::mem::replace(&mut self.failing, true);
                (snapshot, first.then_some(error))
            }
        }
    }

    fn fill(&mut self, snapshot: &mut Snapshot) -> Result<()> {
        let manager = match &self.manager {
            Some(manager) => manager,
            None => self.manager.insert(SessionManager::RequestAsync()?.join()?),
        };
        // No current session comes back as an error with a success code.
        let Ok(session) = manager.GetCurrentSession() else {
            self.track.clear();
            return Ok(());
        };
        snapshot.has_session = true;

        let properties = session.TryGetMediaPropertiesAsync()?.join()?;
        let title = properties.Title()?.to_string_lossy();
        let title = if title.trim().is_empty() {
            "Unknown track".to_owned()
        } else {
            title
        };
        let artist = properties.Artist()?.to_string_lossy();
        snapshot.track = format!("{title}|{artist}");
        snapshot.title = Some(title);
        snapshot.artist = Some(artist);
        snapshot.art = self.art(&properties, &snapshot.track);

        if let Ok(info) = session.GetPlaybackInfo() {
            snapshot.playing = info.PlaybackStatus()? == Status::Playing;
            snapshot.can_seek = info
                .Controls()
                .and_then(|controls| controls.IsPlaybackPositionEnabled())
                .unwrap_or(false);
        }
        // A player may well report a title and no position.
        snapshot.timeline = timeline(&session).ok().flatten();
        Ok(())
    }

    fn art(&mut self, properties: &Properties, track: &str) -> Art {
        let now = display::ticks();
        if self.track != track {
            track.clone_into(&mut self.track);
            self.art_sent = Sent::Nothing;
            self.art_settles = Ticks(now.0 + ART_SETTLES_FOR);
        }
        if now >= self.art_settles {
            return Art::Unchanged;
        }
        // A cover that cannot be read is the same as none.
        let bytes = art_bytes(properties).ok().flatten();
        let sent = bytes
            .as_deref()
            .map_or(Sent::NoCover, |bytes| Sent::Cover(hash(bytes)));
        if self.art_sent == sent {
            return Art::Unchanged;
        }
        self.art_sent = sent;
        bytes
            .and_then(|bytes| imaging::square(&Source::Bytes(&bytes), self.art_side).ok())
            .map_or(Art::None, Art::New)
    }
}

fn timeline(session: &Session) -> Result<Option<Timeline>> {
    let timeline = session.GetTimelineProperties()?;
    let start = timeline.StartTime()?.duration;
    let duration = timeline.EndTime()?.duration - start;
    if duration <= 0 {
        return Ok(None);
    }
    Ok(Some(Timeline {
        position: seconds(timeline.Position()?.duration - start),
        duration: seconds(duration),
        at: Ticks(timeline.LastUpdatedTime()?.universal_time),
    }))
}

#[expect(clippy::cast_precision_loss, reason = "the length of a track")]
fn seconds(ticks: i64) -> f64 {
    ticks as f64 / Ticks::PER_SECOND as f64
}

fn art_bytes(properties: &Properties) -> Result<Option<Vec<u8>>> {
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    let Ok(capacity) = u32::try_from(size) else {
        return Ok(None);
    };
    if size == 0 || size > MAX_ART_BYTES {
        return Ok(None);
    }
    let buffer = Buffer::Create(capacity)?;
    let read = stream
        .ReadAsync(&buffer, capacity, InputStreamOptions::None)?
        .join()?;
    let length = read.Length()? as usize;
    if length == 0 {
        return Ok(None);
    }
    // SAFETY: the buffer holds `length` bytes that nothing writes to any more,
    // and is alive until they have been copied.
    let bytes = unsafe {
        let start = read.cast::<IBufferByteAccess>()?.Buffer()?;
        std::slice::from_raw_parts(start, length).to_vec()
    };
    Ok(Some(bytes))
}

/// FNV-1a. It only has to answer "the same picture as before?", for which one
/// pass over the file beats decoding it.
fn hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(14_695_981_039_346_656_037, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(1_099_511_628_211)
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Previous,
    TogglePlay,
    Next,
    /// To this many seconds into the track.
    Seek(f64),
}

/// Sends a command to the current player. False if there is none, or it refused.
pub fn send(command: Command) -> Result<bool> {
    let manager = SessionManager::RequestAsync()?.join()?;
    let Ok(session) = manager.GetCurrentSession() else {
        return Ok(false);
    };
    match command {
        Command::Previous => session.TrySkipPreviousAsync(),
        Command::TogglePlay => session.TryTogglePlayPauseAsync(),
        Command::Next => session.TrySkipNextAsync(),
        Command::Seek(seconds) => {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_precision_loss,
                reason = "a place in a track"
            )]
            let ticks = (seconds * Ticks::PER_SECOND as f64).round() as i64;
            session.TryChangePlaybackPositionAsync(ticks)
        }
    }?
    .join()
}
