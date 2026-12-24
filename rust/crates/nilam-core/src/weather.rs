//! What Open-Meteo's answers mean.

use crate::json::{self, Lookup, Object, Value};
use crate::playback::Ticks;
use crate::settings::WeatherLocation;
use crate::text::{escape_data, round_to_i32};

pub const CREDIT_TEXT: &str = "Weather data by Open-Meteo.com";
pub const CREDIT_URL: &str = "https://open-meteo.com/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeatherReading {
    /// In whichever unit was asked for.
    pub temp: i32,
    pub high: i32,
    pub low: i32,
    pub description: &'static str,
    /// In Segoe Fluent Icons or Segoe MDL2 Assets, as in the C# app. Only the
    /// comparison with that one still looks at it.
    pub glyph: char,
    /// The WMO weather code.
    pub code: i32,
    pub is_day: bool,
}

/// The weather service sent a response this version does not understand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unexpected;

impl std::fmt::Display for Unexpected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The weather service sent a response this version does not understand.")
    }
}

impl std::error::Error for Unexpected {}

/// Turns a forecast response into a reading.
///
/// # Errors
/// When the response does not have the expected shape: an error, never a zero.
pub fn parse(text: &str) -> Result<WeatherReading, Unexpected> {
    let root = json::parse_object(text)
        .map_err(|_| Unexpected)?
        .ok_or(Unexpected)?;
    let current = root.object("current").ok_or(Unexpected)?;
    let daily = root.object("daily").ok_or(Unexpected)?;
    let temp = current.number("temperature_2m").ok_or(Unexpected)?;
    let code = current.number("weather_code").ok_or(Unexpected)?;

    let is_day = current.number("is_day") != Some(0.0);
    let code = round_to_i32(code);
    let (description, glyph) = conditions(code, is_day);
    Ok(WeatherReading {
        temp: round_to_i32(temp),
        high: round_to_i32(first(daily, "temperature_2m_max").unwrap_or(temp)),
        low: round_to_i32(first(daily, "temperature_2m_min").unwrap_or(temp)),
        description,
        glyph,
        code,
        is_day,
    })
}

fn first(daily: &Object, key: &str) -> Option<f64> {
    daily.array(key)?.first()?.as_number()
}

/// The words and picture for a WMO weather code.
///
/// Every glyph was checked to be in both icon fonts. They have no
/// sun-behind-cloud and a single kind of rain, so those pairs share a picture
/// and the words tell them apart.
fn conditions(wmo: i32, is_day: bool) -> (&'static str, char) {
    const SUN: char = '\u{e706}';
    const MOON: char = '\u{e708}';
    const CLOUD: char = '\u{e753}';
    const FOG: char = '\u{eda8}';
    const RAIN: char = '\u{ea91}';
    const SNOW: char = '\u{edad}';
    const STORM: char = '\u{e945}';
    // A sun at midnight reads as a bug.
    let clear = if is_day { SUN } else { MOON };
    match wmo {
        0 => ("Clear", clear),
        1 => ("Mainly clear", clear),
        2 => ("Partly cloudy", CLOUD),
        3 => ("Overcast", CLOUD),
        45 => ("Fog", FOG),
        48 => ("Freezing fog", FOG),
        51 => ("Light drizzle", RAIN),
        53 => ("Drizzle", RAIN),
        55 => ("Heavy drizzle", RAIN),
        56 | 57 => ("Freezing drizzle", RAIN),
        61 => ("Light rain", RAIN),
        63 => ("Rain", RAIN),
        65 => ("Heavy rain", RAIN),
        66 | 67 => ("Freezing rain", RAIN),
        71 => ("Light snow", SNOW),
        73 => ("Snow", SNOW),
        75 => ("Heavy snow", SNOW),
        77 => ("Snow grains", SNOW),
        80 | 81 => ("Rain showers", RAIN),
        82 => ("Heavy showers", RAIN),
        85 | 86 => ("Snow showers", SNOW),
        95 => ("Thunderstorm", STORM),
        96 | 99 => ("Thunderstorm, hail", STORM),
        _ => ("Weather", CLOUD),
    }
}

/// Where a forecast comes from.
pub const FORECAST_HOST: &str = "api.open-meteo.com";

/// The path and query of a forecast for one place.
#[must_use]
pub fn forecast_path(place: &WeatherLocation, fahrenheit: bool) -> String {
    format!(
        "/v1/forecast?latitude={}&longitude={}&current=temperature_2m,weather_code,is_day\
         &daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1{}",
        place.lat,
        place.lon,
        if fahrenheit {
            "&temperature_unit=fahrenheit"
        } else {
            ""
        }
    )
}

/// "5 MIN", "3 H", "2 D": how old a reading is.
#[must_use]
#[expect(clippy::cast_precision_loss, reason = "the original computes in doubles too")]
pub fn age_text(age: Ticks) -> String {
    const MINUTES_PER_TICK: f64 = 1.0 / 600_000_000.0;
    const HOURS_PER_TICK: f64 = 1.0 / 36_000_000_000.0;
    const DAYS_PER_TICK: f64 = 1.0 / 864_000_000_000.0;
    let age = age.0 as f64;
    if age * MINUTES_PER_TICK < 90.0 {
        format!("{} MIN", round_to_i32(age * MINUTES_PER_TICK).max(1))
    } else if age * HOURS_PER_TICK < 48.0 {
        format!("{} H", round_to_i32(age * HOURS_PER_TICK))
    } else {
        format!("{} D", round_to_i32(age * DAYS_PER_TICK))
    }
}

/// One match from the city search.
#[derive(Clone, Debug, PartialEq)]
pub struct GeoPlace {
    pub name: String,
    pub region: Option<String>,
    pub country: Option<String>,
    pub lat: f64,
    pub lon: f64,
}

impl GeoPlace {
    /// "Kozhikode, Kerala, India": enough to tell two Springfields apart.
    #[must_use]
    pub fn label(&self) -> String {
        let region = self
            .region
            .as_deref()
            .filter(|r| !r.is_empty() && *r != self.name);
        let country = self.country.as_deref().filter(|c| !c.is_empty());
        [Some(self.name.as_str()), region, country]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(", ")
    }
}

pub const SEARCH_HOST: &str = "geocoding-api.open-meteo.com";

/// Path and query of the search for a place. Without a language its names are in
/// English.
#[must_use]
pub fn search_path(query: &str, language: &str) -> String {
    let language = if language.is_empty() { "en" } else { language };
    format!(
        "/v1/search?name={}&count=8&format=json&language={}",
        escape_data(query),
        escape_data(language)
    )
}

/// The places in a search response. None found is an empty list.
///
/// # Errors
/// When the response is not JSON.
pub fn parse_search(text: &str) -> Result<Vec<GeoPlace>, Unexpected> {
    let root = json::parse_object(text)
        .map_err(|_| Unexpected)?
        .unwrap_or_default();
    // The service leaves "results" out when nothing matches.
    let results = root.array("results").unwrap_or_default();
    Ok(results
        .iter()
        .filter_map(|item| {
            let Value::Object(place) = item else { return None };
            Some(GeoPlace {
                name: place.string("name").filter(|n| !n.is_empty())?.to_owned(),
                region: place.string("admin1").map(str::to_owned),
                country: place.string("country").map(str::to_owned),
                lat: place.number("latitude")?,
                lon: place.number("longitude")?,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forecast_is_asked_for_in_the_right_unit() {
        let place = WeatherLocation {
            name: "Berlin".to_owned(),
            lat: 52.52,
            lon: -13.41,
        };
        let path = forecast_path(&place, false);
        assert!(
            path.starts_with("/v1/forecast?latitude=52.52&longitude=-13.41&current="),
            "{path}"
        );
        assert!(!path.contains(char::is_whitespace));
        assert_eq!(forecast_path(&place, true), path + "&temperature_unit=fahrenheit");
    }

    #[test]
    fn a_place_is_searched_for_by_name() {
        let path = search_path("S\u{e3}o Paulo & co", "pt");
        assert_eq!(
            path,
            "/v1/search?name=S%C3%A3o%20Paulo%20%26%20co&count=8&format=json&language=pt"
        );
        assert!(search_path("x", "").ends_with("&language=en"));
    }

    #[test]
    fn a_clear_night_shows_a_moon() {
        let text = r#"{"current":{"temperature_2m":27.5,"weather_code":0,"is_day":0},"daily":{}}"#;
        let r = parse(text).unwrap();
        assert_eq!((r.temp, r.high, r.glyph), (28, 28, '\u{e708}'));
    }

    #[test]
    fn an_unexpected_response_is_an_error_not_a_zero() {
        assert_eq!(parse(r#"{"error":true}"#), Err(Unexpected));
        assert_eq!(parse(""), Err(Unexpected));
    }
}
