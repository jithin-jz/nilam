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

// WPF draws translucent text more solid than asked, and Direct2D does not. So
// the text colours here are what the original's come out as on screen, measured
// in a WPF window. The value the original asks for is in the comment.
/// `8C`
pub const CAPTION: Color = Color::argb(0xb2ff_ffff);
/// `B8`
pub const DIM_WHITE: Color = Color::argb(0xd1ff_ffff);
/// `E0`
pub const BRIGHT_WHITE: Color = Color::argb(0xe9ff_ffff);
/// `E8`
pub const SOFT_WHITE: Color = Color::argb(0xeeff_ffff);
/// `F2`
pub const NEAR_WHITE: Color = Color::argb(0xf5ff_ffff);
/// `B3` in the search box, whose text the original draws in another way.
pub const SEARCH_GLYPH: Color = Color::argb(0xb9ff_ffff);
/// `73` in the search box.
pub const SEARCH_HINT: Color = Color::argb(0x7eff_ffff);
/// The same `F2`, as it comes out of the shadow effect behind the banner.
pub const BANNER_WHITE: Color = Color::argb(0xf3ff_ffff);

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
            border: Color::argb(0x2aff_ffff),
            caption: CAPTION,
            high_contrast,
        }
    }
}
