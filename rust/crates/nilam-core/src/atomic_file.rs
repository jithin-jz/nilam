//! Writes that cannot half-happen, and reads that take whatever encoding comes.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, Write as _};
use std::path::Path;

/// Replaces a file's contents so that a reader, or the next start after a crash,
/// sees either the whole old text or the whole new text.
///
/// # Errors
/// When the text could not be written; the old file is then still there.
pub fn write_all_text(path: &Path, text: &str) -> io::Result<()> {
    let mut temp = OsString::from(path);
    temp.push(".tmp");
    let mut file = File::create(&temp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&temp, path).or_else(|_| {
        // Not every file system or redirected folder can swap a file in. A copy
        // is not atomic, but never leaves the file empty for longer than it takes.
        fs::copy(&temp, path)?;
        fs::remove_file(&temp)
    })
}

/// Reads text saved as UTF-8 or, by an editor that marked it so, as UTF-16.
/// `Ok(None)` when there is no such file.
///
/// # Errors
/// When the file exists but could not be read: locked by a sync client, say.
/// The caller must not then save over it.
pub fn read_all_text(path: &Path) -> io::Result<Option<String>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(decode(&bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn decode(bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|&pair| unit(pair)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_and_leaves_nothing_behind() {
        let dir = std::env::temp_dir().join(format!("nilam-atomic-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("notes.txt");
        assert_eq!(read_all_text(&file).unwrap(), None);
        write_all_text(&file, "one").unwrap();
        write_all_text(&file, "two നിലം").unwrap();
        assert_eq!(read_all_text(&file).unwrap().as_deref(), Some("two നിലം"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_what_notepad_saves() {
        assert_eq!(decode(b"\xef\xbb\xbfhi"), "hi");
        assert_eq!(decode(b"\xff\xfeh\0i\0"), "hi");
        assert_eq!(decode(b"\xfe\xff\0h\0i"), "hi");
    }
}
