//! The `nilam` command. A program of its own, apart from the widgets: it has to
//! go on, and start the installer, while the thing it manages is being stopped and
//! replaced.
//!
//! It only ever installs a published release, never what is on a branch.

mod commands;
mod release;
mod shell;

use std::io::{IsTerminal as _, stdin, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::commands::Tool;
use crate::release::Site;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mut answers = stdin().lock();
    let tool = Tool {
        site: Site::GITHUB,
        folder: installed_in(),
        temp: std::env::temp_dir(),
        out: &mut stdout(),
        // Without a person to ask, removing an app must not happen on a guess.
        answers: stdin().is_terminal().then_some(&mut answers),
        start: &shell::start_script,
    };
    if tool.run(&args) {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// The folder this copy manages. The command is in the install folder's `bin\cli`,
/// so the install is two folders up, which goes on working when Nilam is not in
/// the usual place. A stray copy manages the usual place.
fn installed_in() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| install_above(&exe))
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Nilam"))
}

fn install_above(exe: &Path) -> Option<PathBuf> {
    let folder = exe.ancestors().nth(3)?;
    folder.join("VERSION").is_file().then(|| folder.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_install_is_two_folders_up() {
        let root = std::env::temp_dir().join(format!("nilam-above-{}", std::process::id()));
        let exe = root.join(r"R&D apps\Nilam\bin\cli\nilam.exe");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        assert_eq!(install_above(&exe), None, "no VERSION, no install");
        let install = root.join(r"R&D apps\Nilam");
        std::fs::write(install.join("VERSION"), "3.0.0").unwrap();
        assert_eq!(install_above(&exe), Some(install));
        assert_eq!(install_above(Path::new(r"C:\nilam.exe")), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
