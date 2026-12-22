//! What the user can change, as stored in `settings.json`.

use crate::json::{self, Lookup, Malformed, Object, Value};
use crate::layout::CardId;
use crate::nls::Culture;
use crate::text::{round_to_i32, trim};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UnitChoice {
    #[default]
    Auto,
    Celsius,
    Fahrenheit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockChoice {
    #[default]
    Auto,
    Hour12,
    Hour24,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeatherLocation {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

impl WeatherLocation {
    /// Reads `{ name, lat, lon }`; `None` unless both coordinates are usable.
    #[must_use]
    pub fn from_json(place: Option<&Object>) -> Option<Self> {
        let (lat, lon) = (place.number("lat")?, place.number("lon")?);
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return None;
        }
        let name = place
            .string("name")
            .filter(|n| !trim(n).is_empty())
            .unwrap_or("Weather");
        Some(Self {
            name: name.to_owned(),
            lat,
            lon,
        })
    }
}

/// Everything has a default that reproduces how the widgets behaved before there
/// were any settings, so an absent or partly filled file is always usable.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub units: UnitChoice,
    pub clock: ClockChoice,
    /// Percent, 40 to 100.
    pub card_opacity: i32,
    pub idle_photos: bool,
    /// See-through taskbar on an empty desktop. Off unless chosen: it loads code into Explorer.
    pub clear_taskbar: bool,
    /// Alt+Space app search. Off unless chosen: it takes a key Windows uses for the window menu.
    pub launcher: bool,
    /// Empty means Pictures\wallpaper.
    pub photo_folder: String,
    /// `None` until a city has been chosen.
    pub location: Option<WeatherLocation>,
    hidden: Vec<CardId>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            units: UnitChoice::Auto,
            clock: ClockChoice::Auto,
            card_opacity: Self::DEFAULT_OPACITY,
            idle_photos: true,
            clear_taskbar: false,
            launcher: false,
            photo_folder: String::new(),
            location: None,
            hidden: Vec::new(),
        }
    }
}

impl Settings {
    const SCHEMA_VERSION: f64 = 1.0;
    pub const MIN_OPACITY: i32 = 40;
    pub const MAX_OPACITY: i32 = 100;
    pub const DEFAULT_OPACITY: i32 = 80;

    #[must_use]
    pub fn is_card_enabled(&self, card: CardId) -> bool {
        !self.hidden.contains(&card)
    }

    /// Whether temperatures are wanted in Fahrenheit, the region deciding unless told.
    #[must_use]
    pub fn use_fahrenheit(&self, culture: &Culture) -> bool {
        match self.units {
            UnitChoice::Auto => !culture.is_metric(),
            choice => choice == UnitChoice::Fahrenheit,
        }
    }

    pub fn set_card_enabled(&mut self, card: CardId, on: bool) {
        self.hidden.retain(|&c| c != card);
        if !on {
            self.hidden.push(card);
        }
    }

    #[must_use]
    pub fn to_json(&self) -> String {
        let text = |s: &str| Value::String(s.to_owned());
        let mut root: Object = vec![
            ("version".to_owned(), Value::Number(Self::SCHEMA_VERSION)),
            (
                "units".to_owned(),
                text(match self.units {
                    UnitChoice::Auto => "auto",
                    UnitChoice::Celsius => "c",
                    UnitChoice::Fahrenheit => "f",
                }),
            ),
            (
                "clock".to_owned(),
                text(match self.clock {
                    ClockChoice::Auto => "auto",
                    ClockChoice::Hour12 => "12",
                    ClockChoice::Hour24 => "24",
                }),
            ),
            (
                "cardOpacity".to_owned(),
                Value::Number(f64::from(self.card_opacity)),
            ),
            ("idlePhotos".to_owned(), Value::Bool(self.idle_photos)),
            ("clearTaskbar".to_owned(), Value::Bool(self.clear_taskbar)),
            ("launcher".to_owned(), Value::Bool(self.launcher)),
            ("photoFolder".to_owned(), text(&self.photo_folder)),
            (
                "cards".to_owned(),
                Value::Object(
                    CardId::ALL
                        .into_iter()
                        .map(|card| (card.name().to_owned(), Value::Bool(self.is_card_enabled(card))))
                        .collect(),
                ),
            ),
        ];
        if let Some(place) = &self.location {
            root.push((
                "weather".to_owned(),
                Value::Object(vec![
                    ("name".to_owned(), text(&place.name)),
                    ("lat".to_owned(), Value::Number(place.lat)),
                    ("lon".to_owned(), Value::Number(place.lon)),
                ]),
            ));
        }
        json::to_string(&Value::Object(root))
    }

    /// Falls back to the default for any value it cannot use.
    ///
    /// # Errors
    /// When the text is not JSON at all.
    pub fn from_json(text: &str) -> Result<Self, Malformed> {
        let mut s = Self::default();
        let Some(root) = json::parse_object(text)? else {
            return Ok(s);
        };
        s.units = match root.string("units") {
            Some("c") => UnitChoice::Celsius,
            Some("f") => UnitChoice::Fahrenheit,
            _ => UnitChoice::Auto,
        };
        s.clock = match root.string("clock") {
            Some("12") => ClockChoice::Hour12,
            Some("24") => ClockChoice::Hour24,
            _ => ClockChoice::Auto,
        };
        if let Some(opacity) = root.number("cardOpacity") {
            let (min, max) = (f64::from(Self::MIN_OPACITY), f64::from(Self::MAX_OPACITY));
            s.card_opacity = round_to_i32(opacity.clamp(min, max));
        }
        s.idle_photos = root.bool("idlePhotos").unwrap_or(true);
        s.clear_taskbar = root.bool("clearTaskbar").unwrap_or(false);
        s.launcher = root.bool("launcher").unwrap_or(false);
        root.string("photoFolder")
            .unwrap_or_default()
            .clone_into(&mut s.photo_folder);
        if let Some(cards) = root.object("cards") {
            for card in CardId::ALL {
                s.set_card_enabled(card, cards.bool(card.name()).unwrap_or(true));
            }
        }
        s.location = WeatherLocation::from_json(root.object("weather"));
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_region_decides_the_unit_unless_told() {
        let mut settings = Settings::default();
        assert!(settings.use_fahrenheit(&Culture::named("en-US")));
        assert!(!settings.use_fahrenheit(&Culture::named("ml-IN")));
        settings.units = UnitChoice::Celsius;
        assert!(!settings.use_fahrenheit(&Culture::named("en-US")));
        settings.units = UnitChoice::Fahrenheit;
        assert!(settings.use_fahrenheit(&Culture::named("ml-IN")));
    }

    #[test]
    fn round_trips_through_json() {
        let mut s = Settings {
            card_opacity: 65,
            launcher: true,
            photo_folder: "C:\\R&D".to_owned(),
            ..Settings::default()
        };
        s.set_card_enabled(CardId::Notes, false);
        s.location = Some(WeatherLocation {
            name: "Kozhikode".to_owned(),
            lat: 11.2448,
            lon: 75.7804,
        });
        assert_eq!(Settings::from_json(&s.to_json()), Ok(s));
    }

    #[test]
    fn wrong_types_fall_back_to_defaults() {
        let s = Settings::from_json(
            r#"{"cardOpacity":"60","idlePhotos":1,"cards":[],"weather":{"lat":91,"lon":0}}"#,
        );
        assert_eq!(s, Ok(Settings::default()));
        assert!(Settings::from_json("nope").is_err());
    }
}
