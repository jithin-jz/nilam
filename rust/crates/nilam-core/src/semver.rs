//! Release-number comparison, for `nilam update`.

use crate::text::{is_digit, trim};

/// Turns a git tag such as `v2.0.0` into the bare `2.0.0`.
#[must_use]
pub fn from_tag(tag: &str) -> &str {
    let tag = trim(tag);
    match tag.strip_prefix(['v', 'V']) {
        Some(rest) if rest.starts_with(is_digit) => rest,
        _ => tag,
    }
}

/// Numeric, dot-separated comparison, so 1.10.0 is newer than 1.2.0.
///
/// A part that is missing or not a number counts as zero, which makes `2.0` and
/// `2.0.0` equal and keeps a malformed value from being reported as an update.
#[must_use]
pub fn is_newer(candidate: &str, current: &str) -> bool {
    let a: Vec<i32> = from_tag(candidate).split('.').map(part).collect();
    let b: Vec<i32> = from_tag(current).split('.').map(part).collect();
    (0..a.len().max(b.len()))
        .map(|i| (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0)))
        .find(|(a, b)| a != b)
        .is_some_and(|(a, b)| a > b)
}

fn part(s: &str) -> i32 {
    let is_space = |c: char| matches!(c, '\t'..='\r' | ' ');
    s.trim_matches(is_space).parse::<i32>().map_or(0, |v| v.max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_parts_as_numbers() {
        assert!(is_newer("1.10.0", "1.2.0"));
        assert!(!is_newer("1.2.0", "1.10.0"));
        assert!(!is_newer("2.0", "2.0.0"));
        assert!(is_newer("v2.0.1", "2.0.0"));
    }

    #[test]
    fn garbage_is_never_an_update() {
        assert!(!is_newer("banana", "1.0.0"));
        assert!(!is_newer("<html>404</html>", "1.0.0"));
        assert_eq!(from_tag("vnext"), "vnext");
    }
}
