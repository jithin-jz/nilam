//! The arithmetic and the names behind the brightness sliders.

use crate::nls::upper_invariant;
use crate::text::{is_digit, round_to_i32, trim};

/// What a monitor reports, on a scale of its own.
#[must_use]
pub fn to_percent(current: u32, maximum: u32) -> i32 {
    if maximum == 0 {
        return 0;
    }
    let percent = f64::from(current) * 100.0 / f64::from(maximum);
    round_to_i32(percent.round_ties_even().min(100.0))
}

/// A percentage on the monitor's scale.
#[must_use]
pub fn to_level(percent: i32, maximum: u32) -> u32 {
    let level = f64::from(percent.clamp(0, 100)) * f64::from(maximum) / 100.0;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "between nothing and the maximum"
    )]
    let level = level.round_ties_even() as u32;
    level
}

/// The supported level closest to a percentage. Many panels offer only a handful
/// of steps, and asking for one in between is an error on some.
#[must_use]
pub fn nearest(levels: &[u8], percent: i32) -> u8 {
    let wanted = u8::try_from(percent.clamp(0, 100)).unwrap_or(100);
    let closest = levels.iter().copied().min_by_key(|level| level.abs_diff(wanted));
    closest.unwrap_or(wanted)
}

/// A form both spellings of one monitor share: `DISPLAY\LEN68F1\4&3a&0&UID1_0`,
/// as WMI has it, and `\\?\DISPLAY#LEN68F1#4&3a&0&UID1#{guid}`, as the display
/// functions do. Empty if it is neither.
#[must_use]
pub fn instance_key(id: &str) -> String {
    let units: Vec<u16> = id.replace('#', "\\").encode_utf16().collect();
    let text = String::from_utf16_lossy(&upper_invariant(&units));
    let Some((_, text)) = text.split_once("DISPLAY\\") else {
        return String::new();
    };
    let text = text.split_once("\\{").map_or(text, |(before, _)| before);
    match text.rsplit_once('_') {
        Some((before, count)) if !before.is_empty() && !count.is_empty() && count.chars().all(is_digit) => {
            before.to_owned()
        }
        _ => text.to_owned(),
    }
}

/// WMI hands names back as character codes padded with zeros.
#[must_use]
pub fn decode_name(codes: &[u16]) -> String {
    let end = codes.iter().position(|&code| code == 0).unwrap_or(codes.len());
    trim(&String::from_utf16_lossy(codes.get(..end).unwrap_or_default())).to_owned()
}

/// 2 for `\\.\DISPLAY2`, which is what Windows calls "Display 2". Zero when the
/// name has no number at its end.
#[must_use]
pub fn display_number(device_name: &str) -> u32 {
    let before = device_name.trim_end_matches(is_digit);
    let number = device_name
        .get(before.len()..)
        .and_then(|end| end.parse::<i32>().ok());
    number.map_or(0, i32::unsigned_abs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_become_percentages_and_back() {
        assert_eq!([to_percent(25, 100), to_percent(32, 64)], [25, 50]);
        assert_eq!([to_percent(10, 0), to_percent(120, 100)], [0, 100]);
        assert_eq!(
            [to_level(50, 64), to_level(250, 100), to_level(-4, 100)],
            [32, 100, 0]
        );
    }

    #[test]
    fn a_panel_gets_its_nearest_supported_level() {
        let steps = [0, 25, 50, 75, 100];
        assert_eq!([nearest(&steps, 55), nearest(&steps, 70)], [50, 75]);
        assert_eq!([nearest(&[], 37), nearest(&[], 300)], [37, 100]);
    }

    #[test]
    fn both_spellings_of_a_monitor_match() {
        let wmi = r"DISPLAY\LEN68F1\4&3adeb2d7&0&UID4145_0";
        let api = r"\\?\DISPLAY#LEN68F1#4&3adeb2d7&0&UID4145#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert_eq!(instance_key(wmi), r"LEN68F1\4&3ADEB2D7&0&UID4145");
        assert_eq!(instance_key(wmi), instance_key(api));
        // A device name is not one.
        assert_eq!([instance_key(r"\\.\DISPLAY1"), instance_key("")], ["", ""]);
    }

    #[test]
    fn numbers_and_names_end_where_they_should() {
        let numbers = [r"\\.\DISPLAY2", r"\\.\DISPLAY12", r"\\.\DISPLAY", ""].map(display_number);
        assert_eq!(numbers, [2, 12, 0, 0]);
        assert_eq!(decode_name(&[76, 69, 78, 0, 0, 65]), "LEN");
        assert_eq!(decode_name(&[]), "");
    }
}
