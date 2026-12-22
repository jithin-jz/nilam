//! Temperature, conditions and the day's range for one place.
//!
//! One dropped request should not blank the card for a quarter of an hour: it
//! goes on showing the last good reading and tries again sooner. It refreshes
//! when the computer wakes up or gets on a network, which is when most of those
//! failures happen, and says so when what it shows has gone stale.

use std::cell::Cell;

use nilam_core::layout::CardId;
use nilam_core::nls::Culture;
use nilam_core::playback::Ticks;
use nilam_core::weather::{self, CREDIT_TEXT, CREDIT_URL, FORECAST_HOST, WeatherReading};
use nilam_net::Request;
use windows::core::Result;

use super::{At, CAPTION, Card, Context, Event, LEFT, Open, Rows, TOP, icon, panel, size, text};
use crate::log;
use crate::platform::background::Background;
use crate::platform::canvas::{Area, Canvas, Font, Weight};
use crate::platform::display;
use crate::platform::window::{Cursor, MenuItem, Pointer, Window};
use crate::theme::{BRIGHT_WHITE, Theme, WHITE};

const TEMPERATURE: Font = text(38.0, Weight::Thin);
const ICON: Font = icon(22.0);
const DESCRIPTION: Font = text(12.0, Weight::Regular);
const CREDIT: Font = text(9.0, Weight::Regular);

mod timer {
    pub const CYCLE: usize = 1;
    pub const RETRY: usize = 2;
    pub const AGE: usize = 3;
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
    /// Where the link was drawn last.
    credit: Cell<Area>,
}

impl Weather {
    pub fn new(window: &Window) -> Self {
        window.start_timer(timer::CYCLE, 15 * MINUTE_MS);
        window.start_timer(timer::AGE, MINUTE_MS);
        Self {
            place: "WEATHER".to_owned(),
            note: "",
            reading: None,
            age: None,
            unconfigured: false,
            fetching: false,
            retries_left: 0,
            failures: 0,
            fetched: Background::new(window),
            server: OPEN_METEO,
            credit: Cell::default(),
        }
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
            "WEATHER".clone_into(&mut self.place);
            self.note = "Click to set a city";
            return;
        };
        // Known before the first answer arrives, and still true if none does.
        self.place = culture.upper(&place.name);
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
        let shown = (age.0 > STALE_AFTER).then(|| format!("UPDATED {} AGO", weather::age_text(age)));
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

    fn range(&self) -> String {
        match (&self.age, &self.reading) {
            (Some(age), _) => age.clone(),
            (None, Some((reading, _))) => format!("H:{}°   L:{}°", reading.high, reading.low),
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
        panel(canvas, CardId::Weather, theme)?;
        let (width, height) = size(CardId::Weather);
        let room = width - 2.0 * LEFT;
        let mut rows = Rows {
            canvas,
            left: LEFT,
            y: TOP,
        };
        rows.add(
            &canvas.line_within(&self.place, CAPTION, room)?,
            theme.caption,
            0.0,
            0.0,
        )?;

        // The icon stands beside the temperature, a little below its middle.
        let temperature = canvas.line(&self.temperature(), TEMPERATURE)?;
        let glyph = self
            .reading
            .as_ref()
            .map_or('\u{e753}', |(reading, _)| reading.glyph);
        let icon = canvas.line(glyph.encode_utf8(&mut [0; 4]), ICON)?;
        rows.add(&temperature, WHITE, 0.0, 8.0)?;
        let middle = rows.y - temperature.height / 2.0;
        let icon_top = middle - f32::midpoint(icon.height, 4.0) + 4.0;
        canvas.draw(&icon, LEFT + temperature.width + 8.0, icon_top, BRIGHT_WHITE)?;

        let words = canvas.line_within(self.words(), DESCRIPTION, room - 1.0)?;
        rows.add(&words, BRIGHT_WHITE, 1.0, 2.0)?;
        rows.add(&canvas.line(&self.range(), CAPTION)?, theme.caption, 1.0, 10.0)?;

        // Open-Meteo's terms ask for a link wherever its data is shown.
        let credit = canvas.line("Open-Meteo", CREDIT)?;
        let area = Area::new(
            width - LEFT + 4.0 - credit.width,
            height - TOP + 10.0 - credit.height,
            credit.width,
            credit.height,
        );
        self.credit.set(area);
        canvas.draw(&credit, area.left, area.top, theme.caption)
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
            self.range()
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
            ("BERLIN", "Weather unavailable", 1)
        );
        assert_eq!(card.retries_left, RETRIES - 1);

        tell(&mut card, &window, &settings, &Event::Timer(timer::RETRY));
        assert_eq!(
            (card.temperature().as_str(), card.words()),
            ("29°", "Thunderstorm")
        );
        assert_eq!((card.range().as_str(), card.failures), ("H:32°   L:24°", 0));

        // A page from some hotel's network is not a forecast.
        tell(&mut card, &window, &settings, &Event::Command(command::REFRESH));
        assert_eq!((card.temperature().as_str(), card.failures), ("29°", 1));

        let Some((_, at)) = &mut card.reading else {
            panic!("no reading")
        };
        at.0 -= 50 * Ticks::PER_MINUTE;
        tell(&mut card, &window, &settings, &Event::Timer(timer::AGE));
        assert_eq!(card.range(), "UPDATED 50 MIN AGO");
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
            ("WEATHER", "Click to set a city")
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
