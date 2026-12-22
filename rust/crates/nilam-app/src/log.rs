//! `widgets.log`: one line per event, capped in size.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::platform::display;

const MAX_BYTES: u64 = 256 * 1024;

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Nothing can be reported if the log itself cannot start, and the widgets are
/// still worth running without it.
pub fn start(directory: &Path) {
    let _ = fs::create_dir_all(directory);
    let _ = FILE.set(directory.join("widgets.log"));
}

pub fn info(area: &str, message: &str) {
    write("INFO ", area, message);
}

pub fn warn(area: &str, message: &str) {
    write("WARN ", area, message);
}

pub fn error(area: &str, error: &dyn std::error::Error) {
    write("ERROR", area, &error.to_string());
}

/// A bug: the process ends after this.
pub fn crash(message: &str) {
    write("CRASH", "unhandled", message);
}

/// The log is the last resort: a failure to write it is dropped, never raised.
fn write(level: &str, area: &str, message: &str) {
    let Some(file) = FILE.get() else { return };
    let t = display::now();
    let first_lines = message.replace(['\r', '\n'], " ");
    let line = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}  {level}  {area}: {first_lines}\r\n",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    );
    if fs::metadata(file).is_ok_and(|m| m.len() > MAX_BYTES) {
        let mut old = file.clone().into_os_string();
        old.push(".1");
        let _ = fs::rename(file, old);
    }
    if let Ok(mut out) = OpenOptions::new().create(true).append(true).open(file) {
        let _ = out.write_all(line.as_bytes());
    }
}
