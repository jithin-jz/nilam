//! The clock card's time, by culture and setting.

use crate::nls::{Culture, WallTime};
use crate::settings::ClockChoice;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockReading {
    pub time: String,
    /// Empty on a 24-hour clock.
    pub am_pm: String,
}

#[must_use]
pub fn uses_24_hour(choice: ClockChoice, culture: &Culture) -> bool {
    match choice {
        ClockChoice::Hour24 => true,
        ClockChoice::Hour12 => false,
        // Nothing else in a time pattern uses this letter once quoted text is gone.
        ClockChoice::Auto => unquoted(&culture.short_time_pattern()).contains('H'),
    }
}

#[must_use]
pub fn format(now: WallTime, choice: ClockChoice, culture: &Culture) -> ClockReading {
    let h24 = uses_24_hour(choice, culture);
    let pattern = unquoted(&culture.short_time_pattern());

    // Follow the user's own pattern for the leading zero when it is already in
    // the hour style being shown. When the style was forced the other way the
    // pattern has nothing to say, so use the two digits the card is designed for.
    let (one, two) = if h24 { ("H", "HH") } else { ("h", "hh") };
    let two_digits = !pattern.contains(one) || pattern.contains(two);

    let hour = if h24 { now.hour } else { (now.hour + 11) % 12 + 1 };
    let separator = time_separator(&culture.long_time_pattern());
    let time = if two_digits {
        format!("{hour:02}{separator}{:02}", now.minute)
    } else {
        format!("{hour}{separator}{:02}", now.minute)
    };

    let am_pm = if h24 {
        String::new()
    } else {
        let morning = now.hour < 12;
        let mut designator = culture.designator(morning);
        // A 12-hour clock forced onto a culture without designators would be
        // ambiguous with nothing here.
        if designator.is_empty() {
            if morning { "AM" } else { "PM" }.clone_into(&mut designator);
        }
        culture.upper(&designator)
    };
    ClockReading { time, am_pm }
}

/// The last line of the C# app's clock card, "22 DEC 2026", for the comparison
/// with that.
#[must_use]
pub fn date_line(now: WallTime, culture: &Culture) -> String {
    // One part at a time: beside a day, Windows puts the month in the genitive
    // ("J\u{e4}n." for "J\u{e4}n"), which .NET does not do for the short names.
    culture.upper(
        &["dd", "MMM", "yyyy"]
            .map(|part| culture.date(now, part))
            .join(" "),
    )
}

/// Drops 'quoted literals' and \escaped characters from a format pattern.
fn unquoted(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut quote = None;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '\'' | '"') => quote = Some(c),
            (None, '\\') => {
                chars.next();
            }
            (None, c) => out.push(c),
        }
    }
    out
}

/// What stands between the first two of hours, minutes and seconds in the long
/// time pattern, which is where .NET takes a culture's time separator from.
fn time_separator(pattern: &str) -> String {
    let is_part = |c: char| matches!(c, 'H' | 'h' | 'm' | 's');
    let mut separator = String::new();
    let mut first = None;
    let mut quoted = false;
    for c in pattern.chars() {
        if c == '\'' {
            quoted = !quoted;
        } else if !quoted && is_part(c) {
            match first {
                None => first = Some(c),
                Some(f) if f == c && separator.is_empty() => {}
                Some(_) => return separator,
            }
        } else if first.is_some() {
            separator.push(c);
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENING: WallTime = WallTime {
        year: 2026,
        month: 10,
        day: 13,
        hour: 20,
        minute: 23,
        second: 0,
    };

    #[test]
    fn a_24_hour_culture_shows_the_real_hour() {
        let r = format(EVENING, ClockChoice::Auto, &Culture::named("de-DE"));
        assert_eq!((r.time.as_str(), r.am_pm.as_str()), ("20:23", ""));
    }

    #[test]
    fn a_forced_12_hour_clock_always_has_a_designator() {
        let r = format(EVENING, ClockChoice::Hour12, &Culture::named("de-DE"));
        assert_eq!((r.time.as_str(), r.am_pm.as_str()), ("08:23", "PM"));
    }

    #[test]
    fn quoted_letters_in_a_pattern_are_ignored() {
        assert_eq!(unquoted("h 'Hour' mm\\H tt"), "h  mm tt");
        assert_eq!(time_separator("H.mm.ss"), ".");
        assert_eq!(time_separator("tt hh:mm:ss"), ":");
        assert_eq!(time_separator("HH' h 'mm"), " h ");
    }
}
