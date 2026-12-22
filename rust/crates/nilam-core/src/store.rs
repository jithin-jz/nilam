//! The state folder: where the cards were dragged to, and what was started how often.

use std::path::{Path, PathBuf};
use std::{fs, io};

use crate::json::{self, Lookup, Malformed, Object, Value};
use crate::layout::Point;
use crate::nls::upper_invariant;

/// `layout.json`: only the spots the user dragged a card to, by card name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub locked: bool,
    spots: Vec<(String, Point)>,
}

impl Layout {
    /// # Errors
    /// When the text is not JSON at all.
    pub fn from_json(text: &str) -> Result<Self, Malformed> {
        let mut layout = Self::default();
        let Some(root) = json::parse_object(text)? else {
            return Ok(layout);
        };
        layout.locked = root.bool("_locked").unwrap_or(false);
        for (name, value) in root.iter().filter(|(name, _)| !name.starts_with('_')) {
            if let Value::Object(spot) = value
                && let (Some(left), Some(top)) = (spot.number("Left"), spot.number("Top"))
            {
                layout.set(name, Point { left, top });
            }
        }
        Ok(layout)
    }

    #[must_use]
    pub fn to_json(&self) -> String {
        let mut root: Object = self
            .spots
            .iter()
            .map(|(name, spot)| {
                let left = ("Left".to_owned(), Value::Number(spot.left));
                let top = ("Top".to_owned(), Value::Number(spot.top));
                (name.clone(), Value::Object(vec![left, top]))
            })
            .collect();
        root.push(("_locked".to_owned(), Value::Bool(self.locked)));
        json::to_string(&Value::Object(root))
    }

    #[must_use]
    pub fn get(&self, card: &str) -> Option<Point> {
        self.spots
            .iter()
            .find(|(name, _)| name == card)
            .map(|(_, spot)| *spot)
    }

    pub fn spots(&self) -> impl Iterator<Item = (&str, Point)> {
        self.spots.iter().map(|(name, spot)| (name.as_str(), *spot))
    }

    pub fn set(&mut self, card: &str, spot: Point) {
        match self.spots.iter_mut().find(|(name, _)| name == card) {
            Some((_, old)) => *old = spot,
            None => self.spots.push((card.to_owned(), spot)),
        }
    }

    /// Forgets every dragged spot, so the cards follow each screen's default again.
    pub fn clear(&mut self) {
        self.spots.clear();
    }
}

/// `launcher.json`: how often each app was started from the search, by
/// [`AppEntry::key`](crate::apps::AppEntry::key). Upper and lower case are one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launches(Vec<Started>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Started {
    /// As it was first written.
    key: String,
    /// What keys are compared by.
    upper: Vec<u16>,
    times: u32,
}

impl Launches {
    /// # Errors
    /// When the text is not JSON at all.
    pub fn from_json(text: &str) -> Result<Self, Malformed> {
        const MOST: f64 = 1_000_000.0;
        let mut launches = Self::default();
        let root = json::parse_object(text)?.unwrap_or_default();
        for (key, value) in root.object("launches").into_iter().flatten() {
            if let Some(count) = value.as_number().filter(|count| *count >= 1.0) {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "1 to a million"
                )]
                let count = count.min(MOST) as u32;
                *launches.entry(key) = count;
            }
        }
        Ok(launches)
    }

    #[must_use]
    pub fn to_json(&self) -> String {
        let counts = self
            .iter()
            .map(|(key, count)| (key.to_owned(), Value::Number(count.into())))
            .collect();
        let root = vec![("launches".to_owned(), Value::Object(counts))];
        json::to_string(&Value::Object(root))
    }

    #[must_use]
    pub fn get(&self, key: &str) -> u32 {
        let upper = upper(key);
        self.0
            .iter()
            .find(|known| known.upper == upper)
            .map_or(0, |known| known.times)
    }

    /// One more.
    pub fn count(&mut self, key: &str) {
        let count = self.entry(key);
        *count = count.saturating_add(1);
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, u32)> {
        self.0.iter().map(|known| (known.key.as_str(), known.times))
    }

    fn entry(&mut self, key: &str) -> &mut u32 {
        let upper = upper(key);
        let known = self.0.iter().position(|known| known.upper == upper);
        let at = known.unwrap_or_else(|| {
            self.0.push(Started {
                key: key.to_owned(),
                upper,
                times: 0,
            });
            self.0.len() - 1
        });
        &mut self.0[at].times
    }
}

fn upper(key: &str) -> Vec<u16> {
    upper_invariant(&key.encode_utf16().collect::<Vec<_>>())
}

/// Point this environment variable at a scratch folder to run a separate
/// profile beside the installed copy.
pub const STATE_DIR_VARIABLE: &str = "NILAM_STATE_DIR";

/// Where the state lives, and whether that was overridden.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateDir {
    pub path: PathBuf,
    pub overridden: bool,
}

impl StateDir {
    /// `%APPDATA%\Nilam`, unless the override variable is set. `None` when
    /// Windows has not said where application data goes.
    #[must_use]
    pub fn find() -> Option<Self> {
        let from = |name| std::env::var_os(name).filter(|v| !v.to_string_lossy().trim().is_empty());
        if let Some(dir) = from(STATE_DIR_VARIABLE) {
            return Some(Self {
                path: std::path::absolute(PathBuf::from(dir)).ok()?,
                overridden: true,
            });
        }
        Some(Self {
            path: Path::new(&from("APPDATA")?).join("Nilam"),
            overridden: false,
        })
    }

    #[must_use]
    pub fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    /// Carries positions, notes and the weather location over from the folder a
    /// release under an earlier name used, once: only while there is no state yet.
    ///
    /// The files are copied, not moved, so an older copy that is still installed
    /// keeps working. Returns how many were copied.
    ///
    /// # Errors
    /// When a file could not be copied.
    pub fn import_from(&self, old: &Path) -> io::Result<usize> {
        const FILES: [&str; 3] = ["layout.json", "notes.txt", "weather.json"];
        if ["layout.json", "notes.txt", "settings.json"]
            .iter()
            .any(|name| self.file(name).exists())
        {
            return Ok(0);
        }
        let mut copied = 0;
        for name in FILES {
            let from = old.join(name);
            if from.is_file() && !self.file(name).exists() {
                fs::copy(from, self.file(name))?;
                copied += 1;
            }
        }
        if copied > 0 {
            let note = format!(
                "Nilam (formerly Desktop Widgets) now keeps its layout, notes and settings in:\r\n    {}\r\n\r\n\
                 This folder was copied there and is no longer read. It is safe to delete.\r\n",
                self.path.display()
            );
            fs::write(old.join("MOVED.txt"), note)?;
        }
        Ok(copied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_older_folder_is_copied_once_and_never_over_newer_state() {
        let root = std::env::temp_dir().join(format!("nilam-import-{}", std::process::id()));
        let (old, new) = (root.join("old"), root.join("new"));
        fs::create_dir_all(&old).unwrap();
        fs::create_dir_all(&new).unwrap();
        fs::write(old.join("notes.txt"), "milk").unwrap();
        fs::write(old.join("weather.json"), "{}").unwrap();
        let state = StateDir {
            path: new,
            overridden: true,
        };

        assert_eq!(state.import_from(&old).unwrap(), 2);
        assert_eq!(fs::read_to_string(state.file("notes.txt")).unwrap(), "milk");
        assert!(old.join("notes.txt").exists() && old.join("MOVED.txt").exists());

        fs::write(state.file("notes.txt"), "newer").unwrap();
        assert_eq!(state.import_from(&old).unwrap(), 0);
        assert_eq!(fs::read_to_string(state.file("notes.txt")).unwrap(), "newer");
        assert_eq!(state.import_from(&root.join("missing")).unwrap(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn launch_counts_round_trip_and_ignore_case() {
        let mut launches = Launches::default();
        launches.count("shortcut:c:\\a.lnk");
        launches.count("SHORTCUT:C:\\A.lnk");
        launches.count("packaged:x");
        let text = launches.to_json();
        assert_eq!(text, r#"{"launches":{"shortcut:c:\\a.lnk":2,"packaged:x":1}}"#);
        assert_eq!(Launches::from_json(&text), Ok(launches));
        assert_eq!(Launches::from_json("{{ nope"), Err(Malformed));
    }

    #[test]
    fn layout_round_trips() {
        let mut layout = Layout {
            locked: true,
            ..Layout::default()
        };
        layout.set(
            "Clock",
            Point {
                left: 904.0,
                top: 32.5,
            },
        );
        assert_eq!(
            layout.to_json(),
            r#"{"Clock":{"Left":904,"Top":32.5},"_locked":true}"#
        );
        assert_eq!(Layout::from_json(&layout.to_json()), Ok(layout));
    }
}
