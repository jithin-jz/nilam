//! How busy the computer is, and its battery.
#![expect(unsafe_code, reason = "system queries are only reachable through FFI")]

use std::cell::Cell;

use nilam_core::stats::{self, Battery, CpuTimes};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{
    GetSystemWindowsDirectoryW, GetTickCount, GlobalMemoryStatusEx, MEMORYSTATUSEX,
};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::core::{HSTRING, PCWSTR};

use super::display::size_of_u32;

/// `None` where Windows had no answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub cpu_percent: Option<i32>,
    pub ram_percent: Option<i32>,
    pub disk_free: Option<u64>,
    pub battery: Battery,
}

/// Processor use is what happened since the previous reading.
pub struct Machine {
    before: Cell<Option<CpuTimes>>,
    drive: HSTRING,
}

impl Machine {
    pub fn new() -> Self {
        Self {
            before: Cell::new(cpu_times()),
            drive: windows_drive(),
        }
    }

    pub fn read(&self) -> Reading {
        let now = cpu_times();
        let before = self.before.replace(now);
        Reading {
            cpu_percent: now.zip(before).map(|(now, before)| now.percent_since(before)),
            ram_percent: ram_percent(),
            disk_free: disk_free(&self.drive),
            battery: battery().unwrap_or_default(),
        }
    }
}

fn cpu_times() -> Option<CpuTimes> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: all three are locals.
    unsafe { GetSystemTimes(Some(&raw mut idle), Some(&raw mut kernel), Some(&raw mut user)) }.ok()?;
    let whole = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Some(CpuTimes {
        idle: whole(idle),
        kernel: whole(kernel),
        user: whole(user),
    })
}

fn ram_percent() -> Option<i32> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of_u32::<MEMORYSTATUSEX>(),
        ..Default::default()
    };
    // SAFETY: the structure is a local and says how large it is.
    unsafe { GlobalMemoryStatusEx(&raw mut status) }.ok()?;
    stats::ram_percent(status.ullTotalPhys, status.ullAvailPhys)
}

/// The drive Windows is on, which is not always C:.
fn windows_drive() -> HSTRING {
    let mut path = [0u16; 260];
    // SAFETY: the buffer's length goes along with it.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut path)) } as usize;
    let root = path
        .iter()
        .take(length)
        .position(|&unit| unit == u16::from(b'\\'));
    HSTRING::from_wide(&path[..root.map_or(0, |end| end + 1)])
}

fn disk_free(drive: &HSTRING) -> Option<u64> {
    let mut free = 0;
    // SAFETY: the path outlives the call, and the number is a local.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(drive.as_ptr()), None, None, Some(&raw mut free)) }.ok()?;
    Some(free)
}

/// How long ago somebody last typed or moved the mouse, in milliseconds.
pub fn unused_for() -> u32 {
    let mut last = LASTINPUTINFO {
        cbSize: size_of_u32::<LASTINPUTINFO>(),
        dwTime: 0,
    };
    // SAFETY: the structure is a local and says how large it is; the other call
    // takes nothing. Both count from the same moment, and start over together.
    unsafe {
        if GetLastInputInfo(&raw mut last).as_bool() {
            GetTickCount().wrapping_sub(last.dwTime)
        } else {
            0
        }
    }
}

/// Whether Windows' battery saver is on.
pub fn saves_power() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the structure is a local.
    let read = unsafe { GetSystemPowerStatus(&raw mut status) };
    read.is_ok() && status.SystemStatusFlag == 1
}

/// `None` on a computer without one.
pub fn battery() -> Option<Battery> {
    const CHARGING: u8 = 8;
    const NONE: u8 = 128;
    const UNKNOWN: u8 = 255;
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the structure is a local.
    unsafe { GetSystemPowerStatus(&raw mut status) }.ok()?;
    // "Unknown" has every bit set, "no battery" among them.
    if status.BatteryFlag & NONE != 0 {
        return None;
    }
    Some(Battery {
        percent: (status.BatteryLifePercent != UNKNOWN).then_some(status.BatteryLifePercent),
        on_mains: status.ACLineStatus == 1,
        charging: status.BatteryFlag & CHARGING != 0,
    })
}
