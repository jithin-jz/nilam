//! The apps in the Start menu, what they look like, and starting them.
//!
//! All of it belongs on a [`ShellThread`](super::background::ShellThread).
#![expect(unsafe_code, reason = "the shell's objects are COM")]

use std::fs;
use std::os::windows::fs::MetadataExt as _;
use std::path::Path;

use nilam_core::apps::{AppEntry, AppKind, apps_folder_id, dedupe, is_packaged_id, known_folder_path};
use nilam_core::search::Rights;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
use windows::Win32::System::Com::{
    CLSCTX_ALL, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER, CoCreateInstance, IDispatch, IPersistFile,
    IServiceProvider, STGM_READ,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Shell::{
    AO_NONE, ApplicationActivationManager, BHID_EnumItems, FOLDERID_CommonPrograms, FOLDERID_Programs,
    IApplicationActivationManager, IEnumShellItems, IShellBrowser, IShellDispatch2, IShellFolderViewDual,
    IShellItem, IShellItemImageFactory, IShellLinkW, IShellWindows, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
    SHCreateItemFromParsingName, SHDefExtractIconW, SHELLEXECUTEINFOW, SID_STopLevelBrowser,
    SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, SIIGBF_ICONONLY, SLGP_RAWPATH, SVGIO_BACKGROUND,
    SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellExecuteExW, ShellLink, ShellWindows,
};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON, SW_SHOWNORMAL};
use windows::core::{BSTR, HSTRING, Interface as _, PCWSTR, Result, w};

use super::display::size_of_u32;
use super::imaging::{self, Picture};
use super::shell::{expand, known_folder, take_string};
use crate::log;

/// Every app the Start menu knows, each once.
pub fn scan() -> Vec<AppEntry> {
    let mut apps = Vec::new();
    // Shortcuts come first, and so win over the same app further down.
    for folder in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
        if let Some(folder) = known_folder(&folder) {
            add_shortcuts(&folder, 0, &mut apps);
        }
    }
    if let Err(error) = add_apps_folder(&mut apps) {
        // Shortcuts alone are still worth having.
        log::error("launcher", &error);
    }
    dedupe(apps)
}

/// The files of a folder, then those in the folders below. One that cannot be
/// read is left out.
fn add_shortcuts(folder: &Path, depth: usize, apps: &mut Vec<AppEntry>) {
    const DEEPEST: usize = 6;
    if depth > DEEPEST {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut folders = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        // Asked this way, a link to a folder counts as one.
        let is_folder = entry
            .metadata()
            .is_ok_and(|about| about.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0);
        if is_folder {
            folders.push(path);
        } else {
            apps.extend(from_file(&path));
        }
    }
    for folder in folders {
        add_shortcuts(&folder, depth + 1, apps);
    }
}

fn from_file(path: &Path) -> Option<AppEntry> {
    let extension = path.extension()?;
    let is = |known: &str| extension.eq_ignore_ascii_case(known);
    if !["lnk", "url", "appref-ms"].into_iter().any(is) {
        return None;
    }
    let (name, file) = (path.file_stem()?.to_str()?, path.to_str()?);
    let entry = AppEntry::new(name, AppKind::Shortcut, file);
    if !is("lnk") {
        return Some(entry);
    }
    let Ok(shortcut) = Shortcut::read(path) else {
        return Some(entry);
    };
    // One that goes through "explorer.exe shell:AppsFolder\..." becomes the app
    // itself, with the shortcut's name: people make these to give an app another
    // icon. What is not an app is in the list of all apps anyway.
    match apps_folder_id(&shortcut.target, &shortcut.arguments) {
        None => Some(entry),
        Some(id) if is_packaged_id(id) => {
            let mut app = AppEntry::new(name, AppKind::Packaged, id);
            app.icon = shortcut.icon.is_some().then(|| path.to_owned());
            Some(app)
        }
        Some(_) => None,
    }
}

fn add_apps_folder(apps: &mut Vec<AppEntry>) -> Result<()> {
    // SAFETY: plain calls; every item is owned by the array it is put in.
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(w!("shell:AppsFolder"), None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let (mut next, mut got) = ([None], 0);
            items.Next(&mut next, Some(&raw mut got))?;
            let [Some(item)] = next else { return Ok(()) };
            let (Ok(name), Ok(id)) = (
                item.GetDisplayName(SIGDN_NORMALDISPLAY),
                item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING),
            ) else {
                continue;
            };
            let (name, id) = (take_string(name), take_string(id));
            if name.is_empty() || id.is_empty() {
                continue;
            }
            if is_packaged_id(&id) {
                apps.push(AppEntry::new(&name, AppKind::Packaged, &id));
            } else if let Some(program) = known_folder_path(&id) {
                apps.push(AppEntry::new(&name, AppKind::Program, &program.to_string_lossy()));
            }
        }
    }
}

/// What a .lnk file says, without following it.
struct Shortcut {
    target: String,
    arguments: String,
    /// A file with icons, and which of them.
    icon: Option<(String, i32)>,
}

impl Shortcut {
    fn read(file: &Path) -> Result<Self> {
        // SAFETY: the name outlives its call, and the buffers know their length.
        unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.cast::<IPersistFile>()?
                .Load(&HSTRING::from(file), STGM_READ)?;
            let (mut path, mut arguments, mut icon) = ([0; 1024], [0; 4096], [0; 1024]);
            let mut index = 0;
            link.GetPath(&mut path, std::ptr::null_mut(), SLGP_RAWPATH.0.unsigned_abs())?;
            link.GetArguments(&mut arguments)?;
            link.GetIconLocation(&mut icon, &raw mut index)?;
            let icon = text(&icon);
            Ok(Self {
                target: text(&path),
                arguments: text(&arguments),
                icon: (!icon.is_empty()).then_some((icon, index)),
            })
        }
    }
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

// ---- icons ------------------------------------------------------------------

/// The app's icon, `side` pixels wide, made from one that is `source` wide.
/// `None` when Windows has none for it.
pub fn icon(app: &AppEntry, source: u32, side: u32) -> Option<Picture> {
    let shown = |name: &str| item_icon(name, source, side).ok();
    match app.kind {
        AppKind::Packaged => app
            .icon
            .as_deref()
            .and_then(|file| own_icon(&Shortcut::read(file).ok()?, source, side))
            .or_else(|| shown(&format!(r"shell:AppsFolder\{}", app.target))),
        AppKind::Program => shown(&app.target),
        // From what a shortcut is for rather than from the file itself, which
        // may have an arrow on it or no picture at all.
        AppKind::Shortcut => Shortcut::read(Path::new(&app.target))
            .ok()
            .and_then(|shortcut| {
                own_icon(&shortcut, source, side).or_else(|| shown(&expand(&shortcut.target)))
            })
            .or_else(|| shown(&app.target)),
    }
}

fn own_icon(shortcut: &Shortcut, source: u32, side: u32) -> Option<Picture> {
    let (file, index) = shortcut.icon.as_ref()?;
    let mut icon = HICON::default();
    // SAFETY: the name outlives the call, and the icon is destroyed right after
    // its picture was taken.
    unsafe {
        let file = HSTRING::from(expand(file));
        let found = SHDefExtractIconW(&file, *index, 0, Some(&raw mut icon), None, source);
        if found.is_err() || icon.is_invalid() {
            return None;
        }
        let picture = imaging::from_icon(icon, side);
        let _ = DestroyIcon(icon);
        picture.ok()
    }
}

/// The icon Explorer shows for a file or an app.
fn item_icon(name: &str, source: u32, side: u32) -> Result<Picture> {
    let source = i32::try_from(source).unwrap_or(0);
    let asked = SIZE {
        cx: source,
        cy: source,
    };
    // SAFETY: as above.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(name), None)?;
        let bitmap = item.GetImage(asked, SIIGBF_ICONONLY)?;
        let picture = imaging::from_bitmap(bitmap, side);
        let _ = DeleteObject(bitmap.into());
        picture
    }
}

// ---- starting ---------------------------------------------------------------

/// Starts an app. False if it is one that should not be, which is in the log.
pub fn start(app: &AppEntry, rights: Rights) -> Result<bool> {
    match app.kind {
        AppKind::Packaged => activate(&app.target)?,
        AppKind::Program => {
            let folder = Path::new(&app.target).parent().and_then(Path::to_str);
            open(&app.target, folder.unwrap_or_default(), rights)?;
        }
        AppKind::Shortcut => {
            // The list already has these as the app they open. This is the last
            // line of defence against opening one as it is.
            if let Ok(shortcut) = Shortcut::read(Path::new(&app.target))
                && let Some(id) = apps_folder_id(&shortcut.target, &shortcut.arguments)
            {
                if !is_packaged_id(id) {
                    let what = format!(
                        "not opening {}: it goes through explorer.exe shell:AppsFolder",
                        app.target
                    );
                    log::warn("launcher", &what);
                    return Ok(false);
                }
                activate(id)?;
            } else {
                open(&app.target, "", rights)?;
            }
        }
    }
    Ok(true)
}

fn activate(id: &str) -> Result<()> {
    // SAFETY: the name outlives the call.
    unsafe {
        let manager: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)?;
        manager.ActivateApplication(&HSTRING::from(id), PCWSTR::null(), AO_NONE)?;
    }
    Ok(())
}

/// Opens a file or an address the way a double click does.
///
/// Explorer is asked to do it, so that what opens is Explorer's child as if
/// started from the Start menu, and none of this app's rights or settings pass
/// on to it.
pub fn open(file: &str, folder: &str, rights: Rights) -> Result<()> {
    let verb = match rights {
        Rights::User => "",
        Rights::Administrator => "runas",
    };
    if let Err(error) = open_through_explorer(file, folder, verb) {
        // It may be restarting, or not be the shell here at all.
        log::warn("launcher", &format!("Explorer could not open it: {error}"));
        return open_directly(file, folder, verb);
    }
    Ok(())
}

fn open_through_explorer(file: &str, folder: &str, verb: &str) -> Result<()> {
    /// `CSIDL_DESKTOP`.
    const DESKTOP: i32 = 0;
    // SAFETY: the variants and strings outlive the calls that read them.
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let mut window = 0;
        let desktop: IDispatch = windows.FindWindowSW(
            &VARIANT::from(DESKTOP),
            &VARIANT::default(),
            SWC_DESKTOP,
            &raw mut window,
            SWFO_NEEDDISPATCH,
        )?;
        let browser: IShellBrowser = desktop
            .cast::<IServiceProvider>()?
            .QueryService(&SID_STopLevelBrowser)?;
        let view: IDispatch = browser.QueryActiveShellView()?.GetItemObject(SVGIO_BACKGROUND)?;
        let shell: IShellDispatch2 = view.cast::<IShellFolderViewDual>()?.Application()?.cast()?;
        shell.ShellExecute(
            &BSTR::from(file),
            &VARIANT::from(""),
            &VARIANT::from(folder),
            &VARIANT::from(verb),
            &VARIANT::from(SW_SHOWNORMAL.0),
        )
    }
}

fn open_directly(file: &str, folder: &str, verb: &str) -> Result<()> {
    let (file, folder, verb) = (HSTRING::from(file), HSTRING::from(folder), HSTRING::from(verb));
    let some = |text: &HSTRING| {
        if text.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(text.as_ptr())
        }
    };
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of_u32::<SHELLEXECUTEINFOW>(),
        // This thread may end right after, so everything has to be done by then.
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: some(&verb),
        lpFile: some(&file),
        lpDirectory: some(&folder),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the structure and the strings it points to are locals.
    unsafe { ShellExecuteExW(&raw mut info) }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Instant;

    use super::*;
    use crate::platform::background::{Background, ShellThread};
    use crate::platform::window::Window;

    /// Runs on a thread like the one that does it in the app.
    fn on_shell<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static) -> T {
        let window = Window::hidden("start menu test").unwrap();
        let (sender, results) = channel();
        let work = Background::new(&window);
        work.run_on(&ShellThread::start().unwrap(), move || {
            let _ = sender.send(job());
        });
        results.recv().unwrap()
    }

    #[test]
    fn only_shortcuts_count_and_folders_are_followed_six_deep() {
        let root = std::env::temp_dir().join(format!("nilam-menu-{}", std::process::id()));
        let mut folder = root.clone();
        for depth in 0..8 {
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(format!("Level {depth}.URL")), "").unwrap();
            folder.push("more");
        }
        for name in [
            "a.txt",
            "b.exe",
            "broken.lnk",
            "c.appref-ms",
            ".lnk",
            "folder.lnk",
        ] {
            if name == "folder.lnk" {
                fs::create_dir(root.join(name)).unwrap();
            } else {
                fs::write(root.join(name), "").unwrap();
            }
        }
        let start = root.clone();
        let mut names = on_shell(move || {
            let mut apps = Vec::new();
            add_shortcuts(&start, 0, &mut apps);
            apps.into_iter().map(|app| app.name).collect::<Vec<_>>()
        });
        names.sort();
        let levels = (0..=6).map(|depth| format!("Level {depth}"));
        let expected: Vec<_> = levels.chain(["broken".to_owned(), "c".to_owned()]).collect();
        assert_eq!(names, expected);
        fs::remove_dir_all(root).unwrap();
    }

    /// Prints what is installed, so for the eyes of whoever runs it only.
    #[test]
    #[ignore = "reads the real Start menu"]
    fn the_real_start_menu() {
        let lines = on_shell(|| {
            let start = Instant::now();
            let apps = scan();
            let (read, start) = (start.elapsed(), Instant::now());
            let mut lines: Vec<_> = apps
                .iter()
                .map(|app| {
                    let picture = icon(app, 48, 42).is_some();
                    format!("{}\t{}\t{}\t{picture}", app.name, app.label(), app.target)
                })
                .collect();
            lines.push(format!(
                "{} apps in {read:?}, icons in {:?}",
                apps.len(),
                start.elapsed()
            ));
            lines
        });
        assert!(lines.len() > 1);
        println!("{}", lines.join("\n"));
    }
}
