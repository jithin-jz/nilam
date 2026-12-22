//! "Start with Windows": an entry among the user's programs to run.
//!
//! Releases before 2.0 put a shortcut into the Startup folder instead. It counts
//! as on, and goes as soon as the switch is used: left in place it would start a
//! second copy, or keep starting one the user just turned off.

use std::io;
use std::path::{Path, PathBuf};

use crate::platform::{registry, shell};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

pub struct Entry {
    key: String,
    old_shortcut: Option<PathBuf>,
}

impl Entry {
    pub fn new() -> Self {
        Self {
            key: RUN.to_owned(),
            old_shortcut: shell::startup_folder().map(|folder| folder.join("DesktopWidgets.lnk")),
        }
    }

    pub fn is_on(&self) -> bool {
        registry::read(&self.key, crate::NAME).is_some()
            || self
                .old_shortcut
                .as_ref()
                .is_some_and(|shortcut| shortcut.exists())
    }

    pub fn set(&self, on: bool, program: &Path) -> io::Result<()> {
        if on {
            registry::write_text(&self.key, crate::NAME, &format!("\"{}\"", program.display()))?;
        } else {
            registry::delete(&self.key, crate::NAME)?;
        }
        match &self.old_shortcut {
            Some(shortcut) if shortcut.exists() => std::fs::remove_file(shortcut),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::registry::TestKey;

    #[test]
    fn the_entry_comes_and_goes_and_takes_the_old_one_along() {
        let key = TestKey::new("startup");
        let shortcut = std::env::temp_dir().join(format!("nilam-startup-{}.lnk", std::process::id()));
        let entry = Entry {
            key: key.0.clone(),
            old_shortcut: Some(shortcut.clone()),
        };
        assert!(!entry.is_on());
        std::fs::write(&shortcut, "").unwrap();
        assert!(entry.is_on());

        entry.set(true, Path::new(r"C:\a b\Nilam.exe")).unwrap();
        assert!(entry.is_on() && !shortcut.exists());
        let stored: Vec<u8> = "\"C:\\a b\\Nilam.exe\"\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(registry::read(&key.0, "Nilam"), Some(stored));

        entry.set(false, Path::new("")).unwrap();
        assert!(!entry.is_on());
        entry.set(false, Path::new("")).unwrap();
    }
}
