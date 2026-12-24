//! Temperature, conditions and the day's range for one place.
//!
//! One dropped request should not blank the card for a quarter of an hour: it
//! goes on showing the last good reading and tries again sooner. It refreshes
//! when the computer wakes up or gets on a network, which is when most of those
//! failures happen, and says so when what it shows has gone stale.

use std::cell::Cell;
use std::time::Instant;

use nilam_core::layout::CardId;
use nilam_core::nls::Culture;
use nilam_core::playback::Ticks;
use nilam_core::weather::{self, CREDIT_TEXT, CREDIT_URL, FORECAST_HOST, WeatherReading};
use nilam_net::Request;
use windows::core::Result;

use super::{
    ASCENT, At, BODY, BODY_TOP, Card, Context, Event, FIGURE, FIGURE_TOP, FOOT_TOP, LEFT, Open, drop_beside,
    label, panel, room,
    sky::{self, Sky},
    text,
};
use crate::log;
use crate::platform::background::Background;
use crate::platform::canvas::{Area, Canvas, Font, Weight};
use crate::platform::window::{Cursor, MenuItem, Pointer, Window};
use crate::platform::{display, machine};
use crate::theme::{HINT, TEXT, Theme};

const CREDIT: Font = text(9.0, Weight::Regular);

mod timer {
    pub const CYCLE: usize = 1;
    pub const RETRY: usize = 2;
    pub const AGE: usize = 3;
    pub const LOOK: usize = 4;
    pub const FRAME: usize = 5;
}

mod command {
    pub const REFRESH: u32 = 1;
    pub const CREDIT: u32 = 2;
}

const SECOND_MS: u32 = 1000;
const MINUTE_MS: u32 = 60 * SECOND_MS;
const RETRIES: u32 = 3;
const STALE_AFTER: i64 = 45 * Ticks::PER_MINUTE;
const WAKE_REFRESH_AFTER: i64 = 10 * Ticks::PER_MINUTE;

/// Who to ask. Only the tests ask anyone else.
#[derive(Clone, Copy)]
struct Server {
    host: &'static str,
    port: u16,
    secure: bool,
    user_agent: &'static str,
}

const OPEN_METEO: Server = Server {
    host: FORECAST_HOST,
    port: 443,
    secure: true,
    user_agent: crate::USER_AGENT,
};

/// A reading, or what went wrong in words.
type Answer = std::result::Result<WeatherReading, String>;

pub struct Weather {
    place: String,
    /// What to say as long as there is no reading.
    note: &'static str,
    reading: Option<(WeatherReading, Ticks)>,
    /// Shown in place of the day's range once the reading is old.
    age: Option<String>,
    unconfigured: bool,
    fetching: bool,
    retries_left: u32,
    /// In a row, for the log.
    failures: u32,
    fetched: Background<Answer>,
    server: Server,
    /// Since when the icon moves, if it does, and at what pace.
    moving: Option<(Instant, u32)>,
    /// How far into its movement the icon is.
    seconds: f32,
    /// Where the last paint put it: beside the temperature, however wide that is.
    icon: Cell<Area>,
    /// Where a click opens Open-Meteo's page. Empty while there is nothing of theirs.
    credit: Cell<Area>,
}

impl Weather {
    pub fn new(window: &Window) -> Self {
        window.start_timer(timer::CYCLE, 15 * MINUTE_MS);
        window.start_timer(timer::AGE, MINUTE_MS);
        window.start_timer(timer::LOOK, SECOND_MS);
        Self {
            place: "Weather".to_owned(),
            note: "",
            reading: None,
            age: None,
            unconfigured: false,
            fetching: false,
            retries_left: 0,
            failures: 0,
            fetched: Background::new(window),
            server: OPEN_METEO,
            moving: None,
            seconds: sky::REST,
            icon: Cell::default(),
            credit: Cell::default(),
        }
    }

    /// Lets the icon move while somebody may be looking, and only then: what is
    /// painted behind other windows is a waste of the battery.
    fn look(&mut self, cx: &mut Context) {
        let moves = self.reading.is_some()
            && display::animations()
            && !machine::saves_power()
            && machine::unused_for() < MINUTE_MS
            && cx.window.in_sight();
        let pace = moves.then(|| self.sky().pace());
        if pace == self.moving.map(|(_, pace)| pace) {
            return;
        }
        self.moving = pace.map(|pace| (Instant::now(), pace));
        if let Some(pace) = pace {
            cx.window.start_timer(timer::FRAME, pace);
        } else {
            cx.window.stop_timer(timer::FRAME);
            self.show_icon(sky::REST, cx);
        }
    }

    fn sky(&self) -> Sky {
        self.reading
            .as_ref()
            .map_or(Sky::Cloudy, |(reading, _)| Sky::of(reading.code, reading.is_day))
    }

    fn show_icon(&mut self, seconds: f32, cx: &mut Context) {
        self.seconds = seconds;
        // Not before the first paint, which is what finds it a place.
        cx.repaint_part = Some(self.icon.get()).filter(|icon| icon.width > 0.0);
    }

    fn refresh(&mut self, cx: &mut Context) {
        self.retries_left = RETRIES;
        cx.window.stop_timer(timer::RETRY);
        self.fetch(cx);
    }

    fn fetch(&mut self, cx: &mut Context) {
        cx.repaint = true;
        let culture = Culture::User;
        self.unconfigured = cx.settings.location.is_none();
        let Some(place) = &cx.settings.location else {
            "Weather".clone_into(&mut self.place);
            self.note = "Click to set a city";
            return;
        };
        // Known before the first answer arrives, and still true if none does.
        self.place.clone_from(&place.name);
        if std::mem::replace(&mut self.fetching, true) {
            return;
        }
        let path = weather::forecast_path(place, cx.settings.use_fahrenheit(&culture));
        let Server {
            host,
            port,
            secure,
            user_agent,
        } = self.server;
        self.fetched.run(move || {
            let answer = Request {
                host,
                port,
                secure,
                path: &path,
                user_agent,
            }
            .text()?;
            weather::parse(&answer).map_err(|error| error.to_string())
        });
    }

    fn arrived(&mut self, result: Answer, cx: &mut Context) {
        self.fetching = false;
        cx.repaint = true;
        match result {
            Ok(reading) => {
                if self.failures > 0 {
                    log::info(
                        "weather",
                        &format!("recovered after {} failed attempt(s)", self.failures),
                    );
                }
                self.failures = 0;
                self.age = None;
                self.reading = Some((reading, display::ticks()));
            }
            Err(error) => {
                // One line when a run of failures starts and one when it ends: a
                // laptop asleep all night would fill the log otherwise.
                if self.failures == 0 {
                    log::warn("weather", &error);
                }
                self.failures += 1;
                self.note = "Weather unavailable";
                if self.retries_left > 0 {
                    self.retries_left -= 1;
                    cx.window.start_timer(timer::RETRY, 30 * SECOND_MS);
                }
            }
        }
    }

    /// This morning's temperature must not pass for the current one after a long
    /// time offline.
    fn show_age(&mut self, cx: &mut Context) {
        let Some((_, at)) = &self.reading else { return };
        let age = Ticks(display::ticks().0 - at.0);
        let shown = (age.0 > STALE_AFTER).then(|| format!("{} ago", weather::age_text(age).to_lowercase()));
        cx.repaint = self.age != shown;
        self.age = shown;
    }

    fn temperature(&self) -> String {
        self.reading
            .as_ref()
            .map_or_else(|| "--".to_owned(), |(reading, _)| format!("{}°", reading.temp))
    }

    fn words(&self) -> &str {
        self.reading
            .as_ref()
            .map_or(self.note, |(reading, _)| reading.description)
    }

    /// The day's highest and lowest, or how old the reading is.
    fn range(&self) -> String {
        match (&self.age, &self.reading) {
            (Some(age), _) => age.clone(),
            (None, Some((reading, _))) => format!("{}° / {}°", reading.high, reading.low),
            (None, None) => String::new(),
        }
    }

    /// The same for somebody who does not see where it stands.
    fn range_in_words(&self) -> String {
        match (&self.age, &self.reading) {
            (Some(age), _) => format!("updated {age}"),
            (None, Some((reading, _))) => format!("high {}°, low {}°", reading.high, reading.low),
            (None, None) => String::new(),
        }
    }
}

impl Card for Weather {
    fn handle(&mut self, event: &Event, cx: &mut Context) {
        match event {
            Event::Shown | Event::Timer(timer::CYCLE) | Event::Command(command::REFRESH) => self.refresh(cx),
            Event::Wake => {
                let now = display::ticks();
                if self
                    .reading
                    .as_ref()
                    .is_none_or(|(_, at)| now.0 - at.0 > WAKE_REFRESH_AFTER)
                {
                    self.refresh(cx);
                }
            }
            Event::Timer(timer::RETRY) => {
                cx.window.stop_timer(timer::RETRY);
                self.fetch(cx);
            }
            Event::Timer(timer::AGE) => self.show_age(cx),
            Event::Timer(timer::LOOK) => self.look(cx),
            Event::Timer(timer::FRAME) => {
                if let Some((since, _)) = self.moving {
                    #[expect(clippy::cast_possible_truncation, reason = "less than half a minute")]
                    let seconds = (since.elapsed().as_secs_f64() % sky::CYCLE) as f32;
                    self.show_icon(sky::REST + seconds, cx);
                }
            }
            Event::Delivery => {
                while let Some(result) = self.fetched.next() {
                    self.arrived(result, cx);
                }
            }
            Event::Pointer(Pointer::Press(at)) if self.credit.get().contains(*at) => {
                // A link, not the start of a drag.
                cx.handled = true;
                cx.open = Some(Open::Url(CREDIT_URL));
            }
            Event::Command(command::CREDIT) => cx.open = Some(Open::Url(CREDIT_URL)),
            // An unconfigured card is a button: it opens the place to fix that.
            Event::Click if self.unconfigured => cx.open = Some(Open::Settings),
            _ => {}
        }
    }

    fn paint(&self, canvas: &Canvas, theme: &Theme) -> Result<()> {
        /// Half the height of a figure, which the icon has beside its middle.
        const HALF_FIGURE: f32 = 0.35 * FIGURE.size;
        const ICON: f32 = 52.0;
        panel(canvas, CardId::Weather, theme)?;
        let room = room(CardId::Weather);
        if !canvas.shows(Area::new(LEFT, BODY_TOP, room, BODY.size)) {
            // One more picture of the icon, and nothing else.
            return self.sky().paint(canvas, self.icon.get(), self.seconds, TEXT);
        }
        label(canvas, CardId::Weather, &self.place, theme)?;

        let temperature = canvas.line(&self.temperature(), FIGURE)?;
        canvas.draw(&temperature, LEFT, FIGURE_TOP, TEXT)?;
        let middle = FIGURE_TOP + FIGURE.size * ASCENT - HALF_FIGURE;
        // No gap: the icons have some room around them.
        let icon = Area::new(LEFT + temperature.width, middle - ICON / 2.0, ICON, ICON);
        self.icon.set(icon);
        self.sky().paint(canvas, icon, self.seconds, TEXT)?;

        let words = canvas.line_within(self.words(), BODY, room)?;
        canvas.draw(&words, LEFT, BODY_TOP, TEXT)?;

        // Open-Meteo's terms ask for a link wherever its data is shown.
        let mut left_over = room;
        self.credit.set(Area::default());
        if self.reading.is_some() {
            const GAP: f32 = 6.0;
            let credit = canvas.line("Open-Meteo", CREDIT)?;
            let area = Area::new(
                LEFT + room - credit.width,
                FOOT_TOP + drop_beside(BODY, CREDIT),
                credit.width,
                credit.height,
            );
            let color = if theme.high_contrast { theme.caption } else { HINT };
            canvas.draw(&credit, area.left, area.top, color)?;
            // Easier to hit than letters that small.
            self.credit.set(area.inset(-4.0));
            left_over -= credit.width + GAP;
        }
        let range = canvas.line_within(&self.range(), BODY, left_over)?;
        canvas.draw(&range, LEFT, FOOT_TOP, theme.caption)
    }

    fn description(&self) -> String {
        if self.reading.is_none() {
            return format!("Weather: {}", self.words());
        }
        format!(
            "Weather in {}: {}, {}, {}",
            self.place,
            self.temperature(),
            self.words(),
            self.range_in_words()
        )
    }

    fn menu(&self) -> Vec<MenuItem> {
        vec![
            MenuItem::new(command::REFRESH, "Refresh weather"),
            MenuItem::new(command::CREDIT, CREDIT_TEXT),
        ]
    }

    fn cursor(&self, at: At) -> Cursor {
        if self.credit.get().contains(at) {
            Cursor::Hand
        } else {
            Cursor::Arrow
        }
    }
}

#[cfg(test)]
impl Weather {
    pub fn sample(window: &Window, place: &str, reading: WeatherReading) -> Self {
        let mut card = Self::new(window);
        place.clone_into(&mut card.place);
        card.reading = Some((reading, display::ticks()));
        card
    }

    /// As it looks after so many seconds.
    pub fn at(mut self, seconds: f32) -> Self {
        self.seconds = seconds;
        self
    }

    /// The part that is painted on its own.
    pub fn icon(&self) -> Area {
        self.icon.get()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;
    use std::time::Duration;

    use nilam_core::settings::{Settings, WeatherLocation};

    use super::*;

    const FORECAST: &str = r#"{"current":{"temperature_2m":28.6,"weather_code":95,"is_day":1},
        "daily":{"temperature_2m_max":[31.5],"temperature_2m_min":[23.9]}}"#;

    fn settings() -> Settings {
        let place = WeatherLocation {
            name: "Berlin".to_owned(),
            lat: 52.52,
            lon: 13.41,
        };
        let mut settings = Settings::default();
        settings.location = Some(place);
        settings
    }

    /// Hands events to the card as the app would, until what it fetched is there.
    fn tell(card: &mut Weather, window: &Window, settings: &Settings, event: &Event) {
        card.handle(event, &mut Context::new(settings, window));
        for _ in 0..1000 {
            card.handle(&Event::Delivery, &mut Context::new(settings, window));
            if !card.fetching {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_failure_keeps_the_last_reading_and_an_old_one_says_so() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            for (status, body) in [("503 Busy", ""), ("200 OK", FORECAST), ("200 OK", "<html>")] {
                let (mut stream, _) = listener.accept().unwrap();
                let _ = stream.read(&mut [0u8; 2048]).unwrap();
                let length = body.len();
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
                )
                .unwrap();
            }
        });
        let window = Window::hidden("weather test").unwrap();
        let settings = settings();
        let mut card = Weather::new(&window);
        card.server = Server {
            host: "127.0.0.1",
            port,
            secure: false,
            user_agent: "Test/1",
        };

        tell(&mut card, &window, &settings, &Event::Shown);
        assert_eq!(
            (card.place.as_str(), card.words(), card.failures),
            ("Berlin", "Weather unavailable", 1)
        );
        assert_eq!(card.retries_left, RETRIES - 1);

        tell(&mut card, &window, &settings, &Event::Timer(timer::RETRY));
        assert_eq!(
            (card.temperature().as_str(), card.words()),
            ("29°", "Thunderstorm")
        );
        assert_eq!((card.range().as_str(), card.failures), ("32° / 24°", 0));
        assert_eq!(
            card.description(),
            "Weather in Berlin: 29°, Thunderstorm, high 32°, low 24°"
        );

        // A page from some hotel's network is not a forecast.
        tell(&mut card, &window, &settings, &Event::Command(command::REFRESH));
        assert_eq!((card.temperature().as_str(), card.failures), ("29°", 1));

        let Some((_, at)) = &mut card.reading else {
            panic!("no reading")
        };
        at.0 -= 50 * Ticks::PER_MINUTE;
        tell(&mut card, &window, &settings, &Event::Timer(timer::AGE));
        assert_eq!(card.range(), "50 min ago");
        assert!(card.description().ends_with(", updated 50 min ago"));
        server.join().unwrap();
    }

    #[test]
    fn without_a_city_a_click_opens_the_settings() {
        let window = Window::hidden("weather test").unwrap();
        let settings = Settings::default();
        let mut card = Weather::new(&window);
        tell(&mut card, &window, &settings, &Event::Shown);
        assert_eq!(
            (card.place.as_str(), card.words()),
            ("Weather", "Click to set a city")
        );
        let mut cx = Context::new(&settings, &window);
        card.handle(&Event::Click, &mut cx);
        assert_eq!(cx.open, Some(Open::Settings));
    }

    #[test]
    #[ignore = "asks the real weather service"]
    fn the_real_service_answers() {
        let window = Window::hidden("weather test").unwrap();
        let mut card = Weather::new(&window);
        card.server.user_agent = "Mozilla/5.0";
        tell(&mut card, &window, &settings(), &Event::Shown);
        assert!(card.reading.is_some(), "{}", card.words());
        println!("{}", card.description());
    }
}
