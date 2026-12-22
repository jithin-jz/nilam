//! Random pictures from one folder, for the media card while nothing plays.
//! Files are only ever read, and nothing leaves the computer.

use std::fs;
use std::hash::{BuildHasher as _, Hasher as _, RandomState};
use std::os::windows::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::platform::imaging::{self, Picture, Source};

const EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "bmp", "gif"];

/// A runaway folder - a synced drive, say - must not turn into a long walk.
const MAX_FILES: usize = 5000;
const RESCAN_AFTER: Duration = Duration::from_secs(10 * 60);

pub struct Photos {
    folder: PathBuf,
    /// The size pictures are wanted at, in pixels.
    side: u32,
    files: Vec<PathBuf>,
    scanned: Option<Instant>,
    last: Option<PathBuf>,
}

impl Photos {
    pub fn new(folder: PathBuf, side: u32) -> Self {
        Self {
            folder,
            side,
            files: Vec::new(),
            scanned: None,
            last: None,
        }
    }

    /// Slow: reads the disk and decodes. `None` when there is nothing to show.
    pub fn next(&mut self) -> Option<Picture> {
        if self.scanned.is_none_or(|at| at.elapsed() > RESCAN_AFTER) {
            self.files = scan(&self.folder);
            self.scanned = Some(Instant::now());
        }
        // A few tries: a file may have gone since the scan, or be damaged.
        for _ in 0..5 {
            let index = random_below(self.files.len())?;
            let path = &self.files[index];
            if self.files.len() > 1 && self.last.as_ref() == Some(path) {
                continue; // Never the same one twice running.
            }
            if let Ok(picture) = imaging::square(&Source::File(path), self.side) {
                self.last = Some(path.clone());
                return Some(picture);
            }
            self.files.swap_remove(index);
        }
        None
    }
}

/// `None` for an empty range. Which picture comes next needs no better source.
fn random_below(end: usize) -> Option<usize> {
    let random = RandomState::new().build_hasher().finish();
    #[expect(clippy::cast_possible_truncation, reason = "any bits will do")]
    let random = random as usize;
    random.checked_rem(end)
}

fn scan(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        // One folder that may not be read should not end the walk.
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(data) = entry.metadata() else { continue };
            if data.is_dir() {
                if !is_special(data.file_attributes()) {
                    folders.push(path);
                }
            } else if is_picture(&path) {
                found.push(path);
                if found.len() >= MAX_FILES {
                    return found;
                }
            }
        }
    }
    found
}

/// Hidden, a system folder, or a link: those can loop, or lead far away.
fn is_special(attributes: u32) -> bool {
    const HIDDEN: u32 = 0x2;
    const SYSTEM: u32 = 0x4;
    const REPARSE_POINT: u32 = 0x400;
    attributes & (HIDDEN | SYSTEM | REPARSE_POINT) != 0
}

fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pictures_in_subfolders_and_nothing_else() {
        let root = std::env::temp_dir().join(format!("nilam-photos-{}", std::process::id()));
        fs::create_dir_all(root.join("trip")).unwrap();
        for name in ["a.JPG", "notes.txt", "trip/b.png", "trip/c.webp", "gif"] {
            fs::write(root.join(name), "x").unwrap();
        }
        let mut found = scan(&root);
        found.sort();
        assert_eq!(found, [root.join("a.JPG"), root.join("trip").join("b.png")]);

        // None of them is a real picture: each is tried once and dropped.
        let mut photos = Photos::new(root.clone(), 8);
        assert!(photos.next().is_none());
        assert_eq!(photos.files, Vec::<PathBuf>::new());
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(scan(&root), Vec::<PathBuf>::new());
    }
}
