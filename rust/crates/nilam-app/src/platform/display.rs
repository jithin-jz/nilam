//! The screens and the clock, as Windows reports them.
#![expect(unsafe_code, reason = "system queries are only reachable through FFI")]

use nilam_core::layout::Rect;
use nilam_core::nls::WallTime;
use nilam_core::palette::ContrastTheme;
use nilam_core::playback::Ticks;
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_BTNTEXT, COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW,
    COLOR_WINDOWTEXT, EnumDisplayMonitors, GetMonitorInfoW, GetSysColor, HDC, HMONITOR, MONITORINFO,
    SYS_COLOR_INDEX,
};
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, MONITORINFOF_PRIMARY, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::BOOL;

pub fn now() -> WallTime {
    // SAFETY: takes nothing and always succeeds.
    let t = unsafe { GetLocalTime() };
    WallTime {
        year: t.wYear,
        month: t.wMonth,
        day: t.wDay,
        hour: t.wHour,
        minute: t.wMinute,
        second: t.wSecond,
    }
}

/// The moment, on a scale that daylight saving does not touch: since 1601, the
/// one Windows stamps events with.
pub fn ticks() -> Ticks {
    // SAFETY: takes nothing and always succeeds.
    let t = unsafe { GetSystemTimeAsFileTime() };
    Ticks(i64::from(t.dwHighDateTime) << 32 | i64::from(t.dwLowDateTime))
}

pub fn milliseconds_to_next_minute() -> u32 {
    // SAFETY: as above.
    let t = unsafe { GetLocalTime() };
    60_000u32.saturating_sub(u32::from(t.wSecond) * 1000 + u32::from(t.wMilliseconds))
}

/// Physical pixels per device-independent pixel: 1.5 at 150%.
///
/// One factor for every monitor, because the process is system DPI aware; see
/// `app.manifest`.
pub fn scale() -> f64 {
    // SAFETY: takes nothing and always succeeds.
    f64::from(unsafe { GetDpiForSystem() }) / 96.0
}

pub(super) fn monitors() -> Vec<HMONITOR> {
    unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration
        // and which nothing else touches while it runs.
        let list = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
        list.push(monitor);
        true.into()
    }

    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback gets the vector's address and is done with it on return.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut monitors as isize)) };
    monitors
}

/// The work area of every monitor in device-independent pixels, the primary first.
pub fn work_areas() -> Vec<Rect> {
    let info = |monitor: HMONITOR| {
        let mut info = MONITORINFO {
            cbSize: size_of_u32::<MONITORINFO>(),
            ..Default::default()
        };
        // SAFETY: the structure is writable and says how large it is.
        let read = unsafe { GetMonitorInfoW(monitor, &raw mut info) };
        read.as_bool().then_some(info)
    };
    let mut monitors: Vec<MONITORINFO> = monitors().into_iter().filter_map(info).collect();
    monitors.sort_by_key(|m| m.dwFlags & MONITORINFOF_PRIMARY == 0);

    let scale = scale();
    monitors
        .iter()
        .map(|MONITORINFO { rcWork: r, .. }| {
            let to_dip = |px: i32| f64::from(px) / scale;
            let (width, height) = ((r.right - r.left).max(0), (r.bottom - r.top).max(0));
            Rect::new(to_dip(r.left), to_dip(r.top), to_dip(width), to_dip(height))
        })
        .collect()
}

/// The work area of the monitor the mouse is on, or of the primary one.
pub fn work_area_under_mouse() -> Rect {
    let (areas, scale, mut at) = (work_areas(), scale(), POINT::default());
    // SAFETY: the point is a local.
    let _ = unsafe { GetCursorPos(&raw mut at) };
    let (x, y) = (f64::from(at.x) / scale, f64::from(at.y) / scale);
    let is_here =
        |area: &&Rect| (area.left..=area.right()).contains(&x) && (area.top..=area.bottom()).contains(&y);
    let here = areas.iter().find(is_here).or(areas.first());
    here.copied().unwrap_or_default()
}

/// Whether the user wants things to move: "Animation effects" in Windows' settings.
pub fn animations() -> bool {
    let mut on = BOOL::default();
    // SAFETY: this setting is written as one BOOL.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_err() || on.as_bool()
}

pub fn high_contrast() -> bool {
    let mut info = HIGHCONTRASTW {
        cbSize: size_of_u32::<HIGHCONTRASTW>(),
        ..Default::default()
    };
    // SAFETY: the structure is writable and says how large it is.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            info.cbSize,
            Some((&raw mut info).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    read.is_ok() && info.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// The colours of the contrast theme that is on.
pub fn contrast_theme() -> ContrastTheme {
    let color = |index: SYS_COLOR_INDEX| {
        // SAFETY: takes a number and gives one.
        let [red, green, blue, _] = unsafe { GetSysColor(index) }.to_le_bytes();
        u32::from_be_bytes([0xff, red, green, blue])
    };
    ContrastTheme {
        window: color(COLOR_WINDOW),
        window_text: color(COLOR_WINDOWTEXT),
        highlight: color(COLOR_HIGHLIGHT),
        highlight_text: color(COLOR_HIGHLIGHTTEXT),
        gray_text: color(COLOR_GRAYTEXT),
        control: color(COLOR_BTNFACE),
        control_text: color(COLOR_BTNTEXT),
    }
}

pub(super) const fn size_of_u32<T>() -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "Win32 structures are a few hundred bytes at most"
    )]
    let size = size_of::<T>() as u32;
    size
}
