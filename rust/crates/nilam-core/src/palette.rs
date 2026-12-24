//! The colours of the settings window, which follow Windows' light or dark mode
//! and its accent colour the way Windows' own Settings app does.

/// Colours as `0xAARRGGBB`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: u32,
    pub card: u32,
    pub card_hover: u32,
    pub card_pressed: u32,
    pub stroke: u32,
    pub hover_stroke: u32,
    pub text: u32,
    pub text_dim: u32,
    pub text_faint: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub on_accent: u32,
    /// Behind the glyph of a widget's tile in the C# app. Only the comparison with
    /// that asks for it.
    pub accent_soft: u32,
    pub control: u32,
    pub control_hover: u32,
    pub control_pressed: u32,
    pub control_stroke: u32,
    pub control_text: u32,
    pub input: u32,
    pub input_focus: u32,
    /// The outline and the knob of a switch that is off.
    pub toggle_off: u32,
    /// The part of a slider that is not filled.
    pub track: u32,
    pub thumb: u32,
    pub footer: u32,
    pub divider: u32,
}

/// The blue Windows ships with, in the two shades Fluent uses for it.
const DEFAULT_ON_DARK: u32 = 0x4c_c2ff;
const DEFAULT_ON_LIGHT: u32 = 0x00_5fb8;

impl Palette {
    /// `accent` is `0xRRGGBB`, already the shade for this mode: see [`shade`].
    #[must_use]
    pub fn new(dark: bool, accent: Option<u32>) -> Self {
        let accent = accent.unwrap_or(if dark { DEFAULT_ON_DARK } else { DEFAULT_ON_LIGHT });
        let with_alpha = |alpha: u32| alpha << 24 | accent;
        // Windows 11's Fluent colour values, flattened onto solid surfaces.
        if dark {
            Self {
                background: 0xff20_2020,
                card: 0xff2b_2b2b,
                card_hover: 0xff32_3232,
                card_pressed: 0xff29_2929,
                stroke: 0xff1d_1d1d,
                hover_stroke: 0xff3a_3a3a,
                text: 0xffff_ffff,
                text_dim: 0xffc5_c5c5,
                text_faint: 0xff8b_8b8b,
                accent: with_alpha(0xff),
                accent_hover: with_alpha(0xe6),
                on_accent: 0xff00_0000,
                accent_soft: with_alpha(0x26),
                control: 0xff37_3737,
                control_hover: 0xff3d_3d3d,
                control_pressed: 0xff32_3232,
                control_stroke: 0xff44_4444,
                control_text: 0xffff_ffff,
                input: 0xff33_3333,
                input_focus: 0xff1f_1f1f,
                toggle_off: 0xffa0_a0a0,
                track: 0xff6e_6e6e,
                thumb: 0xff45_4545,
                footer: 0xff1c_1c1c,
                divider: 0xff2e_2e2e,
            }
        } else {
            Self {
                background: 0xfff3_f3f3,
                card: 0xfffb_fbfb,
                card_hover: 0xfff6_f6f6,
                card_pressed: 0xfff2_f2f2,
                stroke: 0xffe5_e5e5,
                hover_stroke: 0xffd6_d6d6,
                text: 0xff1b_1b1b,
                text_dim: 0xff5c_5c5c,
                text_faint: 0xff8a_8a8a,
                accent: with_alpha(0xff),
                accent_hover: with_alpha(0xe6),
                on_accent: 0xffff_ffff,
                accent_soft: with_alpha(0x1a),
                control: 0xfffe_fefe,
                control_hover: 0xfff5_f5f5,
                control_pressed: 0xffef_efef,
                control_stroke: 0xffd9_d9d9,
                control_text: 0xff1b_1b1b,
                input: 0xffff_ffff,
                input_focus: 0xffff_ffff,
                toggle_off: 0xff86_8686,
                track: 0xff8a_8a8a,
                thumb: 0xffff_ffff,
                footer: 0xffeb_ebeb,
                divider: 0xffe0_e0e0,
            }
        }
    }
}

/// What a contrast theme is made of, in the same form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContrastTheme {
    pub window: u32,
    pub window_text: u32,
    pub highlight: u32,
    pub highlight_text: u32,
    pub gray_text: u32,
    pub control: u32,
    pub control_text: u32,
}

impl From<ContrastTheme> for Palette {
    /// Nothing but the colours the user chose, in their usual roles.
    fn from(theme: ContrastTheme) -> Self {
        Self {
            background: theme.window,
            card: theme.window,
            card_hover: theme.window,
            card_pressed: theme.window,
            stroke: theme.window_text,
            hover_stroke: theme.highlight,
            text: theme.window_text,
            text_dim: theme.window_text,
            text_faint: theme.gray_text,
            accent: theme.highlight,
            accent_hover: theme.highlight,
            on_accent: theme.highlight_text,
            accent_soft: theme.window,
            control: theme.control,
            control_hover: theme.control,
            control_pressed: theme.control,
            control_stroke: theme.control_text,
            control_text: theme.control_text,
            input: theme.window,
            input_focus: theme.window,
            toggle_off: theme.window_text,
            track: theme.window_text,
            thumb: theme.window,
            footer: theme.window,
            divider: theme.window_text,
        }
    }
}

/// The shade of the accent colour for filled controls: a lighter one on dark
/// surfaces and a darker one on light ones, so that it has enough contrast.
/// `shades` is what Windows keeps in `AccentPalette`: three lighter ones, the
/// accent itself and three darker, four bytes each.
#[must_use]
pub fn shade(shades: &[u8], dark: bool) -> Option<u32> {
    const ALL: usize = 32;
    let start = if dark { 4 } else { 16 };
    if shades.len() < ALL {
        return None;
    }
    match shades.get(start..start + 3)? {
        &[red, green, blue] => Some(u32::from_be_bytes([0, red, green, blue])),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_is_lighter_on_dark() {
        let shades: Vec<u8> = (0..32).collect();
        assert_eq!(shade(&shades, true), Some(0x04_0506));
        assert_eq!(shade(&shades, false), Some(0x10_1112));
        assert_eq!(shade(&shades[..31], true), None);
        assert_eq!(Palette::new(true, Some(0x12_3456)).accent_soft, 0x2612_3456);
        assert_eq!(Palette::new(false, None).accent, 0xff00_5fb8);
    }
}
