//! The icon in the notification area. With the cards off screen, hidden or all
//! switched off, it is the one handle on the app there is.
#![expect(unsafe_code, reason = "the notification area is only reachable through FFI")]

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetSystemMetrics, HICON, SM_CXSMICON};

use super::display::size_of_u32;
use super::window::{TRAY, Window, app_icon};

/// Shown until dropped. Clicks go to the handler as [`super::window::TrayClick`].
pub struct Tray {
    window: HWND,
    icon: Option<HICON>,
}

impl Tray {
    /// `window` has to outlive the icon.
    pub fn new(window: &Window) -> Self {
        Self {
            window: window.handle(),
            // SAFETY: takes a number and gives one.
            icon: app_icon(unsafe { GetSystemMetrics(SM_CXSMICON) }),
        }
    }

    /// Also right again when the taskbar was made anew, which loses every icon.
    /// False if there is no taskbar yet, as may happen while Windows signs in.
    pub fn show(&self) -> bool {
        // SAFETY: the structure is a local, and says how large it is.
        unsafe { Shell_NotifyIconW(NIM_ADD, &raw const *self.data()) }.as_bool()
    }

    fn data(&self) -> Box<NOTIFYICONDATAW> {
        let mut data = Box::new(NOTIFYICONDATAW {
            cbSize: size_of_u32::<NOTIFYICONDATAW>(),
            hWnd: self.window,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            ..Default::default()
        });
        if let Some(icon) = self.icon {
            data.uFlags |= NIF_ICON;
            data.hIcon = icon;
        }
        for (to, unit) in data.szTip.iter_mut().zip("Nilam".encode_utf16()) {
            *to = unit;
        }
        data
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: as above; the icon is this value's own.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &raw const *self.data());
            if let Some(icon) = self.icon {
                let _ = DestroyIcon(icon);
            }
        }
    }
}
