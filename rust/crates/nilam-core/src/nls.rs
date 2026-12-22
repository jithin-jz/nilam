//! Windows' own language data: patterns, names and casing per culture.
//!
//! .NET Framework answers from the same tables, which is what makes the clock
//! and the banner read the same in both versions.
#![expect(unsafe_code, reason = "the NLS functions are only reachable through FFI")]

use windows::Win32::Foundation::{LPARAM, SYSTEMTIME};
use windows::Win32::Globalization::{
    ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, GetUserDefaultUILanguage, LCIDToLocaleName,
    LCMAP_LINGUISTIC_CASING, LCMAP_LOWERCASE, LCMAP_UPPERCASE, LCMapStringEx, LOCALE_IMEASURE,
    LOCALE_NOUSEROVERRIDE, LOCALE_S1159, LOCALE_S2359, LOCALE_SSHORTTIME, LOCALE_STIMEFORMAT,
};
use windows::core::{PCWSTR, w};

/// A date and time of day, as the clock on the wall shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WallTime {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

/// Whose conventions to follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Culture {
    /// The signed-in user's, with everything they changed in Windows' settings.
    User,
    /// A named culture as Windows ships it.
    Named(Box<[u16]>),
}

impl Culture {
    /// `name` is a tag such as `ml-IN`; the empty string is the invariant culture.
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self::Named(name.encode_utf16().chain([0]).collect())
    }

    fn name(&self) -> PCWSTR {
        match self {
            Self::User => PCWSTR::null(),
            Self::Named(name) => PCWSTR(name.as_ptr()),
        }
    }

    fn info(&self, kind: u32) -> String {
        let kind = match self {
            Self::User => kind,
            Self::Named(_) => kind | LOCALE_NOUSEROVERRIDE,
        };
        // SAFETY: the name is null or ends in a zero, and lives past the call.
        let len = unsafe { GetLocaleInfoEx(self.name(), kind, None) };
        let mut buffer = vec![0u16; usize::try_from(len).unwrap_or(0)];
        if buffer.is_empty() {
            return String::new();
        }
        // SAFETY: as above; the buffer's length is passed along with it.
        let len = unsafe { GetLocaleInfoEx(self.name(), kind, Some(&mut buffer)) };
        until_zero(&buffer, len)
    }

    /// The language of Windows' own texts, as its two or three letters.
    #[must_use]
    pub fn display_language() -> String {
        let mut buffer = [0u16; 85];
        // SAFETY: takes a number and a buffer, whose length goes along.
        let len = unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut buffer), 0) };
        let name = until_zero(&buffer, len);
        name.split('-').next().unwrap_or_default().to_owned()
    }

    /// The short time pattern, `h:mm tt` or `HH:mm` say.
    #[must_use]
    pub fn short_time_pattern(&self) -> String {
        self.info(LOCALE_SSHORTTIME)
    }

    /// The long time pattern, where .NET takes the time separator from.
    #[must_use]
    pub fn long_time_pattern(&self) -> String {
        self.info(LOCALE_STIMEFORMAT)
    }

    /// AM or PM; empty in most 24-hour cultures.
    #[must_use]
    pub fn designator(&self, morning: bool) -> String {
        self.info(if morning { LOCALE_S1159 } else { LOCALE_S2359 })
    }

    /// Whether the region measures in metric units.
    #[must_use]
    pub fn is_metric(&self) -> bool {
        self.info(LOCALE_IMEASURE) != "1"
    }

    /// Formats a date with a pattern such as `dddd`, in the culture's own calendar.
    #[must_use]
    pub fn date(&self, when: WallTime, pattern: &str) -> String {
        let pattern: Vec<u16> = pattern.encode_utf16().chain([0]).collect();
        let date = SYSTEMTIME {
            wYear: when.year,
            wMonth: when.month,
            wDay: when.day,
            ..Default::default()
        };
        let mut buffer = [0u16; 256];
        // SAFETY: both strings end in a zero, and the date and the buffer outlive the call.
        let len = unsafe {
            GetDateFormatEx(
                self.name(),
                // Any flag at all is refused together with a pattern.
                ENUM_DATE_FORMATS_FLAGS(0),
                Some(&raw const date),
                PCWSTR(pattern.as_ptr()),
                Some(&mut buffer),
                PCWSTR::null(),
            )
        };
        until_zero(&buffer, len)
    }

    /// Upper case by the culture's rules: a Turkish dotted i keeps its dot.
    #[must_use]
    pub fn upper(&self, s: &str) -> String {
        let units: Vec<u16> = s.encode_utf16().collect();
        String::from_utf16_lossy(&map(
            self.name(),
            LCMAP_UPPERCASE | LCMAP_LINGUISTIC_CASING,
            &units,
        ))
    }
}

/// .NET's `ToLowerInvariant`.
#[must_use]
pub fn lower_invariant(units: &[u16]) -> Vec<u16> {
    map(w!(""), LCMAP_LOWERCASE, units)
}

/// .NET's `ToUpperInvariant`.
#[must_use]
pub fn upper_invariant(units: &[u16]) -> Vec<u16> {
    map(w!(""), LCMAP_UPPERCASE, units)
}

/// Case mapping never changes how many units a string has. If Windows refuses, the text stays as it is.
fn map(culture: PCWSTR, how: u32, units: &[u16]) -> Vec<u16> {
    if units.is_empty() {
        return Vec::new();
    }
    let mut out = vec![0u16; units.len()];
    // SAFETY: the culture's name is null or zero-terminated, and both slices carry their lengths.
    let len = unsafe { LCMapStringEx(culture, how, units, Some(&mut out), None, None, LPARAM(0)) };
    if usize::try_from(len).is_ok_and(|n| n == units.len()) {
        out
    } else {
        units.to_vec()
    }
}

fn until_zero(buffer: &[u16], len: i32) -> String {
    let written = usize::try_from(len).unwrap_or(0).min(buffer.len());
    let text = &buffer[..written];
    String::from_utf16_lossy(text.split(|&u| u == 0).next().unwrap_or(text))
}
