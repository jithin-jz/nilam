//! Starts a PowerShell script in a window of its own.
#![expect(unsafe_code, reason = "the shell is only reachable through FFI")]

use std::path::{Path, PathBuf};

use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{Error, HSTRING, w};

/// What to run, and with what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    pub file: PathBuf,
    pub install_folder: PathBuf,
    pub purge: bool,
    /// Where it starts. Not in a folder that it is about to delete.
    pub working_folder: PathBuf,
}

impl Script {
    /// The script is a file run with `-File`. Fetching it and running it from
    /// memory in one go is what antivirus programs take for malware when a program
    /// without a signature does it.
    fn arguments(&self) -> String {
        format!(
            "-NoProfile -ExecutionPolicy Bypass -File \"{}\" -InstallDir \"{}\"{}",
            self.file.display(),
            self.install_folder.display(),
            if self.purge { " -Purge" } else { "" }
        )
    }
}

/// Does not wait for it: the script replaces or deletes this very program, which
/// Windows only allows once it has ended.
pub fn start_script(script: &Script) -> Result<(), String> {
    // By its full path, so that no other program of that name can take its place.
    let program = system_folder()
        .ok_or("the Windows folder could not be found")?
        .join(r"WindowsPowerShell\v1.0\powershell.exe");
    // SAFETY: the strings outlive the call.
    let answer = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(program.as_path()),
            &HSTRING::from(script.arguments()),
            &HSTRING::from(script.working_folder.as_path()),
            SW_SHOWNORMAL,
        )
    };
    // Up to 32 it is an error; more means it worked.
    if answer.0.addr() > 32 {
        Ok(())
    } else {
        Err(Error::from_thread().message())
    }
}

fn system_folder() -> Option<PathBuf> {
    let mut path = [0u16; 260];
    // SAFETY: the buffer knows its length.
    let length = unsafe { GetSystemDirectoryW(Some(&mut path)) } as usize;
    let path = path.get(..length).filter(|path| !path.is_empty())?;
    Some(Path::new(&String::from_utf16(path).ok()?).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_with_spaces_and_signs_stay_whole() {
        let mut script = Script {
            file: r"C:\R&D apps\install.ps1".into(),
            install_folder: r"C:\R&D apps\Nilam".into(),
            purge: false,
            working_folder: r"C:\".into(),
        };
        let expected = r#"-NoProfile -ExecutionPolicy Bypass -File "C:\R&D apps\install.ps1" -InstallDir "C:\R&D apps\Nilam""#;
        assert_eq!(script.arguments(), expected);
        script.purge = true;
        assert_eq!(script.arguments(), format!("{expected} -Purge"));
    }

    #[test]
    fn powershell_is_where_it_is_looked_for() {
        let program = system_folder()
            .unwrap()
            .join(r"WindowsPowerShell\v1.0\powershell.exe");
        assert!(program.is_file(), "{}", program.display());
    }
}
