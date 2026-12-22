//! Nilam: desktop widgets for Windows, living beneath every window.
#![windows_subsystem = "windows"]

mod app;
mod cards;
mod clear_taskbar;
mod desktop_layer;
mod edit_menu;
mod launcher;
mod log;
mod platform;
mod settings;
mod theme;

use std::path::Path;
use std::process::ExitCode;

use nilam_core::nls;
use nilam_core::store::StateDir;

use crate::platform::background::Com;
use crate::platform::signal::{Event, SingleInstance};

/// Folder, registry, mutex and event name. No spaces.
const NAME: &str = "Nilam";

/// How the app introduces itself to the weather service.
const USER_AGENT: &str = concat!(
    "Nilam/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/jithin-jz/nilam)"
);

fn main() -> ExitCode {
    let Some(state) = StateDir::find() else {
        return ExitCode::FAILURE;
    };
    let profile = profile_suffix(&state);
    let exit_name = format!("{NAME}.Exit{profile}");

    // Asks the running copy to save and close. The installer uses it, so that
    // replacing the exe does not mean killing a process that may be mid-write.
    if std::env::args().any(|arg| arg == "--exit") {
        Event::set_existing(&exit_name);
        return ExitCode::SUCCESS;
    }

    // See `settings::run`: the settings window has a process of its own.
    let is_settings = std::env::args().any(|arg| arg == "--settings");
    let reload_name = format!("{NAME}.Reload{profile}");
    let show_name = format!("{NAME}.Settings.Show{profile}");
    let lock = if is_settings { "Settings" } else { "SingleInstance" };

    // A second launch - the startup entry plus a manual start, say - would stack
    // a duplicate set of cards on the desktop.
    let Ok(Some(_instance)) = SingleInstance::claim(&format!("{NAME}.{lock}{profile}")) else {
        if is_settings {
            // It is open. That one comes to the front instead.
            Event::set_existing(&show_name);
        }
        return ExitCode::SUCCESS;
    };

    log::start(&state.path);
    import_from_older_release(&state);
    std::panic::set_hook(Box::new(|info| log::crash(&info.to_string())));

    let run = || {
        let _com = Com::start()?;
        if is_settings {
            return settings::run(state, &Event::create(&show_name)?, reload_name);
        }
        let exit = Event::create(&exit_name)?;
        let reload = Event::create(&reload_name)?;
        app::run(state, &exit, &reload)
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error("startup", &error);
            platform::window::show_error(&format!(
                "Nilam could not start.\n\n{}\n\nDetails were written to widgets.log.",
                error.message()
            ));
            ExitCode::FAILURE
        }
    }
}

/// Before 2.0 the app had another name, and its files another folder.
fn import_from_older_release(state: &StateDir) {
    // A separate profile starts empty, whatever else is on this computer.
    let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|_| !state.overridden) else {
        return;
    };
    let old = Path::new(&local).join("KiroDesktopWidgets");
    match state.import_from(&old) {
        Ok(0) => {}
        Ok(copied) => log::info(
            "store",
            &format!("copied {copied} file(s) from {}", old.display()),
        ),
        Err(error) => log::error("store", &error),
    }
}

/// An instance pointed at another state folder is a separate profile with its
/// own lock, so it can run beside the installed copy. The suffix is a hash of
/// the folder because a mutex name cannot hold a path.
fn profile_suffix(state: &StateDir) -> String {
    if !state.overridden {
        return String::new();
    }
    let path: Vec<u16> = state.path.to_string_lossy().encode_utf16().collect();
    // FNV-1a, 32-bit.
    let hash = nls::upper_invariant(&path)
        .into_iter()
        .fold(2_166_136_261u32, |hash, unit| {
            (hash ^ u32::from(unit)).wrapping_mul(16_777_619)
        });
    format!(".{hash:08X}")
}
