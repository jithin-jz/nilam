//! .NET's idea of letters, white space and rounding, where it differs from Rust's.

use std::fmt::Write as _;

use unicode_general_category::{GeneralCategory, get_general_category};

/// `char.IsLetterOrDigit`. Half of a surrogate pair is neither, so an emoji
/// ends a word; Rust's `is_alphanumeric` also takes vowel signs and "\u{b2}".
#[must_use]
pub fn is_letter_or_digit(unit: u16) -> bool {
    char::from_u32(u32::from(unit)).is_some_and(|c| {
        use GeneralCategory as G;
        matches!(
            get_general_category(c),
            G::UppercaseLetter
                | G::LowercaseLetter
                | G::TitlecaseLetter
                | G::ModifierLetter
                | G::OtherLetter
                | G::DecimalNumber
        )
    })
}

/// `char.IsDigit`: a decimal digit of any script.
#[must_use]
pub fn is_digit(c: char) -> bool {
    get_general_category(c) == GeneralCategory::DecimalNumber
}

/// `string.Trim()`.
#[must_use]
pub fn trim(s: &str) -> &str {
    s.trim_matches(char::is_whitespace)
}

/// Trimmed, with every run of white space - tabs and line breaks from a paste
/// included - made one space.
#[must_use]
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Uri.EscapeDataString`: fit to be a value in a web address.
#[must_use]
pub fn escape_data(s: &str) -> String {
    let mut escaped = String::with_capacity(s.len());
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            escaped.push(char::from(byte));
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }
    escaped
}

/// `(int)Math.Round(d)`: halves go to the even neighbour, and a value that does
/// not fit comes out as the smallest integer, as the x86 instruction leaves it.
#[must_use]
pub fn round_to_i32(d: f64) -> i32 {
    let rounded = d.round_ties_even();
    if rounded >= f64::from(i32::MIN) && rounded <= f64::from(i32::MAX) {
        #[expect(clippy::cast_possible_truncation, reason = "checked to be in range")]
        let whole = rounded as i32;
        whole
    } else {
        i32::MIN
    }
}

/// `string.Equals(a, b, OrdinalIgnoreCase)` for names that are plain ASCII on one side.
#[must_use]
pub fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}
