//! `settings.json`, which the widgets read and the settings window writes.

use std::io;
use std::path::PathBuf;

use nilam_core::atomic_file::{read_all_text, write_all_text};
use nilam_core::settings::{Settings, WeatherLocation};
use nilam_core::store::StateDir;

use crate::log;
use crate::platform::shell;

const FILE: &str = "settings.json";

/// Always something usable: what cannot be read is as if it were not there.
pub fn load(state: &StateDir) -> Settings {
    let mut settings = read(state);
    if settings.location.is_none() {
        settings.location = location_before_2_0(state);
    }
    settings
}

pub fn save(state: &StateDir, settings: &Settings) -> io::Result<()> {
    write_all_text(&state.file(FILE), &settings.to_json())
}

/// Where the pictures for the media card are looked for unless told otherwise.
pub fn default_pictures() -> Option<PathBuf> {
    shell::pictures_folder().map(|pictures| pictures.join("wallpaper"))
}

/// Where releases before 2.0 kept the one setting they had.
fn location_before_2_0(state: &StateDir) -> Option<WeatherLocation> {
    let text = read_all_text(&state.file("weather.json")).ok()??;
    match nilam_core::json::parse_object(&text) {
        Ok(root) => WeatherLocation::from_json(root.as_ref()),
        Err(error) => {
            log::error("settings", &error);
            None
        }
    }
}

fn read(state: &StateDir) -> Settings {
    let file = state.file(FILE);
    let text = match read_all_text(&file) {
        Ok(Some(text)) => text,
        Ok(None) => return Settings::default(),
        Err(error) => {
            log::error("settings", &error);
            return Settings::default();
        }
    };
    Settings::from_json(&text).unwrap_or_else(|error| {
        // Kept for a person to look at; the next save would replace it.
        log::error("settings", &error);
        if let Err(error) = std::fs::copy(&file, state.file("settings.json.bad")) {
            log::error("settings", &error);
        }
        Settings::default()
    })
}
