//! The taskbars, what is open on their monitors, and the helper that paints them.
//!
//! Windows 11 draws the taskbar inside Explorer, so its look can only be changed
//! from in there. `taskbar\NilamTaskbar.dll` does that. It is the original's own
//! and unchanged: `taskbar\Protocol.h` says what it understands.
#![expect(
    unsafe_code,
    reason = "other programs' windows are only reachable through FFI"
)]

use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::windows::io::AsRawHandle as _;
use std::os::windows::process::CommandExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use std::{fs, io};

use nilam_core::taskbar::{WindowFacts, counts_as_open, is_shell_surface};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, HWND, LPARAM, RECT, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITOR_FROM_FLAGS, MonitorFromWindow,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::SystemInformation::{
    IMAGE_FILE_MACHINE, IMAGE_FILE_MACHINE_AMD64, OSVERSIONINFOW,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, GetCurrentProcess, GetProcessTimes, IsWow64Process2, OpenProcess, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GWL_EXSTYLE, GWL_STYLE, GetClassNameW, GetForegroundWindow,
    GetLayeredWindowAttributes, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, HWND_MESSAGE,
    IsIconic, IsWindowVisible, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, WINDOW_LONG_PTR_INDEX, WM_COPYDATA, WS_EX_LAYERED,
};
use windows::core::{BOOL, PWSTR, w};

use super::display::{self, size_of_u32};
use super::window::Window;

/// One monitor's taskbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Bar {
    window: isize,
    monitor: Monitor,
}

type Monitor = isize;

impl Bar {
    /// Whether nothing but the desktop can be seen on the same monitor.
    pub fn is_on_empty_desktop(&self, busy: &HashSet<Monitor>) -> bool {
        !busy.contains(&self.monitor)
    }
}

/// The main one first.
pub fn bars() -> Vec<Bar> {
    /// Only there so that a list changing underneath cannot loop.
    const MOST: usize = 64;
    let mut bars = Vec::new();
    // SAFETY: lookups by class name; the strings are static.
    unsafe {
        bars.extend(FindWindowW(w!("Shell_TrayWnd"), None));
        let mut last = None;
        while bars.len() < MOST {
            last = FindWindowExW(None, last, w!("Shell_SecondaryTrayWnd"), None).ok();
            match last {
                Some(window) => bars.push(window),
                None => break,
            }
        }
    }
    let bar = |window: HWND| Bar {
        window: window.0 as isize,
        monitor: monitor(window, MONITOR_DEFAULTTONEAREST).unwrap_or_default(),
    };
    bars.into_iter().map(bar).collect()
}

fn monitor(window: HWND, or: MONITOR_FROM_FLAGS) -> Option<Monitor> {
    // SAFETY: a window that has gone is on no monitor, no more.
    let monitor = unsafe { MonitorFromWindow(window, or) };
    (!monitor.is_invalid()).then_some(monitor.0 as isize)
}

/// The monitors of these taskbars that have something open on them.
pub fn busy_monitors(bars: &[Bar]) -> HashSet<Monitor> {
    struct Look {
        busy: HashSet<Monitor>,
        wanted: HashSet<Monitor>,
    }
    unsafe extern "system" fn visit(window: HWND, look: LPARAM) -> BOOL {
        // SAFETY: the structure below, which outlives the enumeration and which
        // nothing else touches while it runs.
        let look = unsafe { &mut *(look.0 as *mut Look) };
        if is_open(window) {
            look.busy.extend(monitor(window, MONITOR_DEFAULTTONULL));
        }
        // Stop as soon as every taskbar's monitor is known to be busy.
        (!look.busy.is_superset(&look.wanted)).into()
    }

    let mut look = Look {
        busy: HashSet::new(),
        wanted: bars.iter().map(|bar| bar.monitor).collect(),
    };
    // SAFETY: takes nothing.
    let front = unsafe { GetForegroundWindow() };
    if !front.is_invalid() && is_shell_surface(&class_name(front), &program(front)) {
        look.busy.extend(monitor(front, MONITOR_DEFAULTTONEAREST));
    }
    if !look.busy.is_superset(&look.wanted) {
        // SAFETY: the callback gets the structure's address and is done with it
        // on return. That it stopped early is not an error.
        let _ = unsafe { EnumWindows(Some(visit), LPARAM(&raw mut look as isize)) };
    }
    look.busy
}

fn is_open(window: HWND) -> bool {
    // The cheapest questions first: most windows are invisible.
    // SAFETY: a window that has gone makes these fail, no more. So it is below.
    if unsafe { !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() } {
        return false;
    }
    let long = |index: WINDOW_LONG_PTR_INDEX| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "32 bits of flags"
        )]
        // SAFETY: as above.
        let bits = unsafe { GetWindowLongPtrW(window, index) } as u32;
        bits
    };
    let mut area = RECT::default();
    // SAFETY: as above; the rectangle is a local.
    let _ = unsafe { GetWindowRect(window, &raw mut area) };
    let facts = WindowFacts {
        style: long(GWL_STYLE),
        ex_style: long(GWL_EXSTYLE),
        width: area.right - area.left,
        height: area.bottom - area.top,
        class_name: &class_name(window),
    };
    // What costs a call into another component comes last.
    counts_as_open(&facts) && !is_cloaked(window) && !is_transparent(window, facts.ex_style)
}

/// Hidden without being invisible: on another virtual desktop, say.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: the value is a local of the size that is passed along.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of_u32::<u32>(),
        )
    };
    read.is_ok() && cloaked != 0
}

/// Some programs keep a see-through window over the whole screen.
fn is_transparent(window: HWND, ex_style: u32) -> bool {
    if ex_style & WS_EX_LAYERED.0 == 0 {
        return false;
    }
    let (mut alpha, mut flags) = (u8::MAX, LAYERED_WINDOW_ATTRIBUTES_FLAGS::default());
    // SAFETY: both are locals.
    let read =
        unsafe { GetLayeredWindowAttributes(window, None, Some(&raw mut alpha), Some(&raw mut flags)) };
    read.is_ok() && flags.contains(LWA_ALPHA) && alpha == 0
}

fn class_name(window: HWND) -> String {
    let mut name = [0; 256];
    // SAFETY: the buffer knows its length.
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0)])
}

/// The file name of the program a window belongs to. Empty if Windows does not say.
fn program(window: HWND) -> String {
    let Some(process) = Process::of(window) else {
        return String::new();
    };
    let mut path = [0; 1024];
    let mut length = 1024;
    // SAFETY: the buffer is as long as the call is told.
    let named = unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &raw mut length,
        )
    };
    if named.is_err() {
        return String::new();
    }
    let path = String::from_utf16_lossy(&path[..length as usize]);
    path.rsplit('\\').next().unwrap_or_default().to_owned()
}

struct Process(HANDLE);

impl Process {
    fn of(window: HWND) -> Option<Self> {
        let mut id = 0;
        // SAFETY: the id is a local.
        unsafe {
            GetWindowThreadProcessId(window, Some(&raw mut id));
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id)
                .ok()
                .map(Self)
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of an open handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// How long the Explorer with the taskbar has been running. Zero without one.
pub fn explorer_age() -> Duration {
    // SAFETY: a lookup by class name.
    let bar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) };
    let Some(process) = bar.ok().and_then(Process::of) else {
        return Duration::ZERO;
    };
    let (mut started, mut other) = (FILETIME::default(), [FILETIME::default(); 3]);
    let [ended, kernel, user] = &mut other;
    // SAFETY: all four are locals.
    let read = unsafe { GetProcessTimes(process.0, &raw mut started, ended, kernel, user) };
    if read.is_err() {
        return Duration::ZERO;
    }
    let started = i64::from(started.dwHighDateTime) << 32 | i64::from(started.dwLowDateTime);
    let ticks = u64::try_from(display::ticks().0 - started).unwrap_or(0);
    Duration::from_micros(ticks / 10)
}

// ---- the helper in Explorer -------------------------------------------------

/// The part of the helper that takes orders.
#[derive(Clone, Copy)]
pub struct Agent(HWND);

/// `NilamCommand`: five 32-bit numbers, the lowest byte first.
type Order = [u32; 5];

impl Agent {
    /// `None` while the helper is not running in Explorer.
    pub fn find() -> Option<Self> {
        // SAFETY: a lookup by class name among windows that only take messages.
        let found = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("NilamTaskbarAgent.1"), None) };
        found.ok().map(Self)
    }

    /// Makes one taskbar clear, or lets it look as Windows wants it. False if
    /// that did not work yet: the helper may not know the taskbar, or Explorer
    /// may be busy.
    pub fn set(self, bar: Bar, clear: bool, from: &Window) -> bool {
        const SET: u32 = 1;
        const APPLIED: usize = 1;
        const CLEAR: u32 = 1;
        const HIDE_LINE: u32 = 2;
        const SEE_THROUGH: u32 = 0;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "handles of windows have 32 bits in every process"
        )]
        let window = bar.window as u32;
        let look = if clear { CLEAR | HIDE_LINE } else { 0 };
        self.send([SET, window, look, SEE_THROUGH, std::process::id()], from) == Some(APPLIED)
    }

    /// Every taskbar as Windows wants it.
    pub fn restore_all(self, from: &Window) {
        const RESTORE_ALL: u32 = 2;
        self.send([RESTORE_ALL, 0, 0, 0, std::process::id()], from);
    }

    fn send(self, order: Order, from: &Window) -> Option<usize> {
        /// "NLTB"
        const MAGIC: usize = 0x4e4c_5442;
        const TIMEOUT_MS: u32 = 1000;
        let order = order.map(u32::to_le);
        let data = COPYDATASTRUCT {
            dwData: MAGIC,
            cbData: size_of_u32::<Order>(),
            lpData: (&raw const order).cast_mut().cast(),
        };
        let mut result = 0;
        // SAFETY: everything pointed to is a local, and Windows copies the data
        // for the other program.
        let sent = unsafe {
            SendMessageTimeoutW(
                self.0,
                WM_COPYDATA,
                WPARAM(from.handle().0 as usize),
                LPARAM(&raw const data as isize),
                SMTO_ABORTIFHUNG,
                TIMEOUT_MS,
                Some(&raw mut result),
            )
        };
        (sent.0 != 0).then_some(result)
    }
}

/// The helper's files: a DLL, and a small program that gets it into Explorer.
#[derive(Clone, Debug)]
pub struct Helper {
    dll: PathBuf,
    loader: PathBuf,
    /// Where the copy that Explorer gets is kept.
    copies: PathBuf,
}

impl Helper {
    /// Or a sentence on why taskbars cannot be made clear here.
    ///
    /// The files have to be in the folder beside this program. They are not
    /// looked for elsewhere, because the DLL gets into Explorer.
    pub fn find() -> Result<Self, &'static str> {
        /// Windows 11, the first whose taskbar the helper knows.
        const FIRST_BUILD: u32 = 22000;
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of_u32::<OSVERSIONINFOW>(),
            ..Default::default()
        };
        let (mut process, mut machine) = (IMAGE_FILE_MACHINE::default(), IMAGE_FILE_MACHINE::default());
        // SAFETY: the structure says how large it is, and all three are locals.
        unsafe {
            let _ = RtlGetVersion(&raw mut version);
            let _ = IsWow64Process2(GetCurrentProcess(), &raw mut process, Some(&raw mut machine));
        }
        if version.dwMajorVersion < 10 || version.dwBuildNumber < FIRST_BUILD {
            return Err("Needs Windows 11");
        }
        if machine != IMAGE_FILE_MACHINE_AMD64 {
            return Err("Needs 64-bit Windows on an Intel or AMD processor");
        }
        let folder = std::env::current_exe()
            .unwrap_or_default()
            .with_file_name("taskbar");
        let helper = Self {
            dll: folder.join("NilamTaskbar.dll"),
            loader: folder.join("NilamTaskbarLoader.exe"),
            copies: std::env::temp_dir().join("Nilam"),
        };
        if helper.dll.is_file() && helper.loader.is_file() {
            Ok(helper)
        } else {
            Err("Not included in this copy of Nilam - it comes with the published releases")
        }
    }

    /// Gets the helper into Explorer. Takes a while. The error is a sentence.
    pub fn load(&self) -> Result<(), String> {
        const LONGEST_MS: u32 = 60_000;
        let dll = self
            .stage()
            .map_err(|error| format!("the agent could not be copied to the temp folder ({error})"))?;
        // An antivirus may not let it run.
        let mut loader = Command::new(&self.loader)
            .arg(dll)
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .map_err(|error| format!("the loader could not be started ({error})"))?;
        // SAFETY: the handle is open for as long as `loader` lives.
        let ended =
            unsafe { WaitForSingleObject(HANDLE(loader.as_raw_handle()), LONGEST_MS) } == WAIT_OBJECT_0;
        if !ended {
            let _ = loader.kill();
        }
        let code = loader
            .wait()
            .ok()
            .filter(|_| ended)
            .and_then(|status| status.code());
        match code {
            Some(0) => Ok(()),
            code => Err(format!(
                "the taskbar agent did not start (loader exit code {}; see {})",
                code.unwrap_or(-1),
                self.copies.join("taskbar-agent.log").display()
            )),
        }
    }

    /// Explorer keeps the DLL open until it restarts, so it never gets the
    /// installed file: an update could not replace that, nor an uninstall delete
    /// it. It gets a copy named after its content. Copies that older versions
    /// left behind are deleted once Explorer has let go of them.
    fn stage(&self) -> io::Result<PathBuf> {
        const PREFIX: &str = "NilamTaskbar-";
        let folder = &self.copies;
        let content = fs::read(&self.dll)?;
        let name: String = nilam_net::sha256(&content).map_err(io::Error::other)?[..8]
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect();
        fs::create_dir_all(folder)?;
        let mut target = folder.join(format!("{PREFIX}{name}.dll"));
        if fs::read(&target).ok().as_deref() != Some(&content[..]) {
            let own = std::process::id();
            let temporary = folder.join(format!("{PREFIX}{name}.{own}.tmp"));
            fs::write(&temporary, &content)?;
            if fs::rename(&temporary, &target).is_err() {
                // In use and wrong: leave it there, and take a name of our own.
                target = folder.join(format!("{PREFIX}{name}-{own}.dll"));
                fs::rename(&temporary, &target)?;
            }
        }
        for old in fs::read_dir(folder)?.flatten() {
            let is_copy = |name: &OsStr| name.to_string_lossy().starts_with(PREFIX);
            if is_copy(&old.file_name()) && old.path() != target {
                // One that Explorer still has open stays for the next time.
                let _ = fs::remove_file(old.path());
            }
        }
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_copy_is_named_after_its_content_and_replaces_older_ones() {
        let root = std::env::temp_dir().join(format!("nilam-stage-{}", std::process::id()));
        let folder = root.join("copies");
        fs::create_dir_all(&folder).unwrap();
        let helper = Helper {
            dll: root.join("NilamTaskbar.dll"),
            loader: root.join("none.exe"),
            copies: root.join("copies"),
        };
        fs::write(&helper.dll, "abc").unwrap();
        fs::write(folder.join("NilamTaskbar-0123456789ABCDEF.dll"), "old").unwrap();
        fs::write(folder.join("taskbar-agent.log"), "kept").unwrap();
        // The start of the SHA-256 of "abc", from the standard's own example.
        let expected = folder.join("NilamTaskbar-BA7816BF8F01CFEA.dll");
        let files = || {
            let mut names: Vec<_> = fs::read_dir(&folder)
                .unwrap()
                .map(|f| f.unwrap().file_name())
                .collect();
            names.sort();
            names
        };

        assert_eq!(helper.stage().unwrap(), expected);
        assert_eq!(
            files(),
            ["NilamTaskbar-BA7816BF8F01CFEA.dll", "taskbar-agent.log"]
        );
        // One that was tampered with is written again, one that is right is not.
        fs::write(&expected, "xyz").unwrap();
        assert_eq!(helper.stage().unwrap(), expected);
        assert_eq!(fs::read_to_string(&expected).unwrap(), "abc");
        let before = fs::metadata(&expected).unwrap().modified().unwrap();
        assert_eq!(helper.stage().unwrap(), expected);
        assert_eq!(fs::metadata(&expected).unwrap().modified().unwrap(), before);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_wrong_copy_in_use_is_left_alone() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const SHARE_READ: u32 = 1;
        let root = std::env::temp_dir().join(format!("nilam-stage-busy-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let helper = Helper {
            dll: root.join("NilamTaskbar.dll"),
            loader: root.join("none.exe"),
            copies: root.join("copies"),
        };
        fs::write(&helper.dll, "abc").unwrap();
        let first = helper.stage().unwrap();
        fs::write(&first, "wrong").unwrap();
        let busy = fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ)
            .open(&first)
            .unwrap();
        let second = helper.stage().unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read_to_string(&second).unwrap(), "abc");
        assert!(
            helper
                .load()
                .unwrap_err()
                .starts_with("the loader could not be started")
        );
        drop(busy);
        fs::remove_dir_all(root).unwrap();
    }

    /// Needs the helper to be running in Explorer already, so an installed Nilam
    /// with the clear taskbar on. That one's taskbars are left as they should be.
    #[test]
    #[ignore = "changes the real taskbar for a moment"]
    fn the_real_taskbar_turns_clear_and_back() {
        let window = Window::hidden("taskbar test").unwrap();
        let (bars, agent) = (bars(), Agent::find().expect("no helper in Explorer"));
        let busy = busy_monitors(&bars);
        println!(
            "{} taskbars, {} busy, Explorer is {:?} old, helper: {:?}",
            bars.len(),
            busy.len(),
            explorer_age(),
            Helper::find().map(|_| ())
        );
        assert!(!bars.is_empty() && explorer_age() > Duration::ZERO);
        let pause = || std::thread::sleep(Duration::from_millis(1200));
        for clear in [false, true, false] {
            println!("clear: {clear}");
            for bar in &bars {
                assert!(agent.set(*bar, clear, &window));
            }
            pause();
        }
        for bar in &bars {
            assert!(agent.set(*bar, bar.is_on_empty_desktop(&busy), &window));
        }
    }

    /// Prints every window and whether it counts, to hold against the original.
    #[test]
    #[ignore = "looks at the windows that are open"]
    fn the_real_windows() {
        unsafe extern "system" fn visit(window: HWND, _: LPARAM) -> BOOL {
            let (open, class) = (is_open(window), class_name(window));
            println!("window {} {open} {class} {}", window.0 as isize, program(window));
            true.into()
        }
        // SAFETY: the callback needs nothing.
        unsafe { EnumWindows(Some(visit), LPARAM(0)) }.unwrap();
    }
}
