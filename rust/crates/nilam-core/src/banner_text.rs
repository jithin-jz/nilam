//! How the weekday banner's word is cut up for letter spacing.

use unicode_general_category::{GeneralCategory, get_general_category};

use crate::nls::{Culture, WallTime};

/// Today's name in capitals, by the culture's own casing rules.
#[must_use]
pub fn day_name(now: WallTime, culture: &Culture) -> String {
    culture.upper(&culture.date(now, "dddd"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pieces {
    /// One piece per letter, to be drawn with space between them.
    Tracked(Vec<char>),
    /// A script that cannot be cut up - Arabic, Hebrew, the Indic scripts, Thai:
    /// cutting strands its vowel signs and breaks its joins. Drawn as one run.
    Whole(String),
}

#[must_use]
pub fn pieces(word: &str) -> Pieces {
    let mut letters = Vec::new();
    let mut chars = word.chars().peekable();
    while let Some(c) = chars.next() {
        let marked = chars
            .peek()
            .is_some_and(|&next| is_combining(next) && takes_marks(c));
        if marked || !stands_alone(c) {
            return Pieces::Whole(word.to_owned());
        }
        letters.push(c);
    }
    Pieces::Tracked(letters)
}

fn is_combining(c: char) -> bool {
    use GeneralCategory as G;
    matches!(
        get_general_category(c),
        G::NonspacingMark | G::SpacingMark | G::EnclosingMark
    )
}

fn takes_marks(base: char) -> bool {
    use GeneralCategory as G;
    !is_combining(base) && !matches!(get_general_category(base), G::Format | G::Control | G::Unassigned)
}

fn stands_alone(c: char) -> bool {
    matches!(c,
        '\0'..'\u{590}'                 // Latin, Greek, Cyrillic, Armenian
        | '\u{10a0}'..='\u{10ff}'       // Georgian
        | '\u{3040}'..='\u{30ff}'       // kana
        | '\u{4e00}'..='\u{9fff}'       // CJK ideographs
        | '\u{ac00}'..='\u{d7a3}') // Hangul syllables
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn latin_is_tracked_and_malayalam_is_whole() {
        assert_eq!(pieces("TUE"), Pieces::Tracked(vec!['T', 'U', 'E']));
        assert_eq!(pieces("ചൊവ്വ"), Pieces::Whole("ചൊവ്വ".to_owned()));
    }
}
