//! The colours that depend on a setting or on Windows itself.

use nilam_core::text::round_to_i32;

use crate::platform::canvas::Color;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub background: Color,
    pub border: Color,
    pub caption: Color,
    pub high_contrast: bool,
}

pub const WHITE: Color = Color::argb(0xffff_ffff);

/// What a card is there to say: figures, titles, values.
pub const TEXT: Color = Color::argb(0xf5ff_ffff);
/// What that is about: labels, dates, units. A contrast theme wants it as bright
/// as the rest, so cards take it from [`Theme::caption`].
pub const CAPTION: Color = Color::argb(0xb2ff_ffff);
/// What stands in for text that is not there yet.
pub const HINT: Color = Color::argb(0x7eff_ffff);
/// The banner's, which has a shadow behind it.
pub const BANNER_WHITE: Color = Color::argb(0xf3ff_ffff);

/// Sky blue, for the track that plays and nothing else.
pub const ACCENT: Color = Color::argb(0xff38_bdf8);

/// Around everything that floats on the desktop.
pub const HAIRLINE: Color = Color::argb(0x1aff_ffff);

impl Theme {
    pub fn new(opacity_percent: i32, high_contrast: bool) -> Self {
        if high_contrast {
            // Windows contrast themes ask for exactly this: nothing
            // translucent, nothing dim.
            return Self {
                background: Color::argb(0xff00_0000),
                border: WHITE,
                caption: WHITE,
                high_contrast,
            };
        }
        let alpha = round_to_i32(f64::from(opacity_percent * 255) / 100.0)
            .clamp(0, 255)
            .unsigned_abs();
        Self {
            background: Color::argb(alpha << 24 | 0x12_1215),
            border: HAIRLINE,
            caption: CAPTION,
            high_contrast,
        }
    }
}
