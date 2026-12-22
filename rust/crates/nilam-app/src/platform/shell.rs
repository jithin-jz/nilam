//! Handing things to other programs.
#![expect(unsafe_code, reason = "the shell is only reachable through FFI")]

use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP,
    SendInput, VIRTUAL_KEY, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Pictures, FOLDERID_Startup, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS,
    FileOpenDialog, IFileOpenDialog, IShellItem, KF_FLAG_DEFAULT, SHCreateItemFromParsingName,
    SHGetKnownFolderPath, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::{Error, GUID, HSTRING, PWSTR, Result, w};

use super::display::size_of_u32;
use super::window::Window;

/// Opens a web page in the user's browser.
pub fn open_url(url: &'static str) -> Result<()> {
    open(&HSTRING::from(url))
}

/// Opens a folder in Explorer.
pub fn open_folder(path: &Path) -> Result<()> {
    open(&HSTRING::from(path))
}

fn open(what: &HSTRING) -> Result<()> {
    // SAFETY: the strings outlive the call.
    let result = unsafe { ShellExecuteW(None, w!("open"), what, None, None, SW_SHOWNORMAL) };
    // Above 32 is success; the rest are error codes from another age.
    if result.0 as usize > 32 {
        Ok(())
    } else {
        Err(Error::from_thread())
    }
}

/// Opens the settings window: this program once more, in a process of its own.
/// See `settings::run`.
pub fn open_settings() -> std::io::Result<()> {
    let this = std::env::current_exe()?;
    hand_over_foreground();
    Command::new(this).arg("--settings").spawn().map(drop)
}

/// Lets the user pick a folder. `None` if they changed their mind.
pub fn pick_folder(owner: &Window, title: &str, start: &Path) -> Result<Option<PathBuf>> {
    // SAFETY: the strings outlive the calls, and what the shell hands over is
    // owned by exactly one wrapper.
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)?;
        dialog.SetTitle(&HSTRING::from(title))?;
        // A folder that is gone only means that the dialog starts elsewhere.
        if let Ok(folder) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None) {
            let _ = dialog.SetFolder(&folder);
        }
        match dialog.Show(Some(owner.handle())) {
            Err(error) if error.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let path = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        Ok(Some(take_string(path).into()))
    }
}

/// A file or folder of the installation. It is looked for beside this program
/// and in the folders above, because a development build lies deeper than an
/// installed one.
pub fn find_above(name: &Path) -> Option<PathBuf> {
    const LEVELS: usize = 5;
    let this = std::env::current_exe().ok()?;
    this.ancestors()
        .skip(1)
        .take(LEVELS)
        .map(|folder| folder.join(name))
        .find(|path| path.exists() && *path != this)
}

/// Wherever Windows keeps it: `OneDrive` likes to move it.
pub fn pictures_folder() -> Option<PathBuf> {
    known_folder(&FOLDERID_Pictures)
}

/// What is in here starts when the user signs in.
pub fn startup_folder() -> Option<PathBuf> {
    known_folder(&FOLDERID_Startup)
}

pub(super) fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: the id outlives the call, and the string is this function's to free.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let text = path.to_hstring();
        CoTaskMemFree(Some(path.0.cast_const().cast()));
        Some(PathBuf::from(text.to_os_string()))
    }
}

/// Takes over a string the shell made.
///
/// # Safety
/// It must be a string to be freed with `CoTaskMemFree`, and not be used again.
pub(super) unsafe fn take_string(from: PWSTR) -> String {
    // SAFETY: promised by the caller.
    unsafe {
        let text = from.to_hstring().to_string_lossy();
        CoTaskMemFree(Some(from.0.cast_const().cast()));
        text
    }
}

/// Lets whatever is started next come to the front, though it is not this app
/// that has the keyboard then. Only works while this app does.
pub fn hand_over_foreground() {
    // SAFETY: takes no pointer.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// Fills in `%NAME%`; one that is not set stays as it is.
pub fn expand(text: &str) -> String {
    let source = HSTRING::from(text);
    // SAFETY: the string outlives both calls, and the buffer's length goes along.
    unsafe {
        let mut buffer = vec![0u16; ExpandEnvironmentStringsW(&source, None) as usize];
        let length = ExpandEnvironmentStringsW(&source, Some(&mut buffer)) as usize;
        match buffer.get(..length.saturating_sub(1)) {
            Some(units) if length > 0 => String::from_utf16_lossy(units),
            _ => text.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    Previous,
    PlayPause,
    Next,
}

/// Presses a media key, for a player that does not report to Windows.
pub fn press(key: MediaKey) {
    let key = match key {
        MediaKey::Previous => VK_MEDIA_PREV_TRACK,
        MediaKey::PlayPause => VK_MEDIA_PLAY_PAUSE,
        MediaKey::Next => VK_MEDIA_NEXT_TRACK,
    };
    let stroke = [
        stroke(key, KEYEVENTF_EXTENDEDKEY),
        stroke(key, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
    ];
    #[expect(clippy::cast_possible_wrap, reason = "a few dozen bytes")]
    let size = size_of_u32::<INPUT>() as i32;
    // SAFETY: the events are a local, and their size is the structure's.
    unsafe { SendInput(&stroke, size) };
}

fn stroke(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    let ki = KEYBDINPUT {
        wVk: key,
        dwFlags: flags,
        ..Default::default()
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_names_are_filled_in() {
        assert_eq!(
            expand(r"%SystemRoot%\x"),
            format!(r"{}\x", std::env::var("SystemRoot").unwrap())
        );
        assert_eq!(expand(r"C:\Fotos & mehr"), r"C:\Fotos & mehr");
        assert_eq!(expand("%NO_SUCH_NAME%"), "%NO_SUCH_NAME%");
        assert_eq!(expand(""), "");
    }
}
