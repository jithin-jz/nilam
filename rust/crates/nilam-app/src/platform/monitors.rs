//! How bright each display is.
//!
//! A laptop's own panel is reached through WMI and an external monitor over its
//! cable (DDC/CI); neither way works for the other kind. All of this blocks: a
//! monitor takes tens of milliseconds to answer.
#![expect(unsafe_code, reason = "WMI is COM, and monitors are handles")]

use std::collections::HashMap;
use std::time::Duration;

use nilam_core::brightness::{decode_name, display_number, instance_key, nearest, to_level, to_percent};
use windows::Win32::Devices::Display::{
    DestroyPhysicalMonitor, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR,
    GetVCPFeatureAndVCPFeatureReply, PHYSICAL_MONITOR, SetVCPFeature,
};
use windows::Win32::Foundation::{HANDLE, S_OK};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, GetMonitorInfoW, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{VARIANT, VT_ARRAY, VT_I4, VT_UI1};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY,
    WBEM_GENERIC_FLAG_TYPE, WBEM_INFINITE, WbemLocator,
};
use windows::core::{BSTR, Error, HSTRING, PCWSTR, Result, w};

use super::display::{self, size_of_u32};
use crate::log;

/// One screen, and the way to it.
pub struct Display {
    pub name: String,
    pub detail: String,
    /// What it reported when it was found. `None` if it cannot be changed.
    pub percent: Option<i32>,
    route: Route,
}

enum Route {
    Panel { wmi: Wmi, path: BSTR, levels: Vec<u8> },
    Cable { monitor: Monitor, maximum: u32 },
    None,
}

impl Display {
    pub fn set(&self, percent: i32) -> Result<()> {
        match &self.route {
            Route::Panel { wmi, path, levels } => wmi.set_brightness(path, nearest(levels, percent)),
            Route::Cable { monitor, maximum } => monitor.set_brightness(to_level(percent, *maximum)),
            Route::None => Ok(()),
        }
    }
}

/// Every connected display. Only to be used on this thread, which needs COM in
/// its free-threaded form.
pub fn find() -> Vec<Display> {
    let wmi = Wmi::connect();
    // Normal on a desktop computer, which has no panel: WMI answers "not
    // supported". External monitors are still worth offering.
    let panels = wmi.as_ref().map_err(Clone::clone).and_then(panels);
    let panels = panels.unwrap_or_else(|error| {
        log::info("brightness", &format!("no built-in panel through WMI: {error}"));
        Vec::new()
    });
    // Without them the rows are called "Display 1" and so on.
    let names = wmi.as_ref().map_err(Clone::clone).and_then(names);
    let names = names.unwrap_or_else(|error| {
        log::warn("brightness", &format!("could not read monitor names: {error}"));
        HashMap::new()
    });

    let (offered, mut found): (Vec<_>, Vec<_>) = panels.into_iter().unzip();
    for (device, number, monitor) in display::monitors().into_iter().flat_map(physical) {
        let key = instance_key(&device);
        if !key.is_empty() && offered.contains(&key) {
            continue;
        }
        let numbered = match number {
            0 => format!("Display {}", found.len() + 1),
            number => format!("Display {number}"),
        };
        let name = names.get(&key).cloned();
        let external = || "External monitor".to_owned();
        found.push(if let Some((current, maximum)) = monitor.brightness() {
            Display {
                detail: name.as_ref().map_or_else(external, |_| numbered.clone()),
                name: name.unwrap_or(numbered),
                percent: Some(to_percent(current, maximum)),
                route: Route::Cable { monitor, maximum },
            }
        } else {
            Display {
                name: name.unwrap_or(numbered),
                detail: "Can't be changed from Windows. If the monitor's own menu has DDC/CI, turn it on."
                    .to_owned(),
                percent: None,
                route: Route::None,
            }
        });
    }
    found
}

/// The panels, each with the key of its monitor.
fn panels(wmi: &Wmi) -> Result<Vec<(String, Display)>> {
    let mut methods = HashMap::new();
    for item in wmi.all("WmiMonitorBrightnessMethods")? {
        let path: BSTR = (&value(&item, w!("__PATH"))?).try_into()?;
        methods.insert(instance_name(&item)?.to_ascii_lowercase(), path);
    }
    let mut found = Vec::new();
    for reading in wmi.all("WmiMonitorBrightness")? {
        let instance = instance_name(&reading)?;
        let is_active = bool::try_from(&value(&reading, w!("Active"))?).unwrap_or(false);
        let Some(path) = methods.get(&instance.to_ascii_lowercase()).filter(|_| is_active) else {
            continue;
        };
        let levels = numbers(&value(&reading, w!("Level"))?);
        let display = Display {
            name: "Built-in display".to_owned(),
            detail: "Laptop screen".to_owned(),
            percent: Some(i32::try_from(&value(&reading, w!("CurrentBrightness"))?)?),
            route: Route::Panel {
                wmi: wmi.clone(),
                path: path.clone(),
                levels: levels
                    .into_iter()
                    .filter_map(|level| level.try_into().ok())
                    .collect(),
            },
        };
        found.push((instance_key(&instance), display));
    }
    Ok(found)
}

/// What the monitors call themselves, such as "LEN T24i-30", by their keys.
fn names(wmi: &Wmi) -> Result<HashMap<String, String>> {
    let mut names = HashMap::new();
    for item in wmi.all("WmiMonitorID")? {
        let codes = numbers(&value(&item, w!("UserFriendlyName"))?);
        let codes: Vec<u16> = codes
            .into_iter()
            .filter_map(|code| code.try_into().ok())
            .collect();
        let name = decode_name(&codes);
        if !name.is_empty() {
            names.insert(instance_key(&instance_name(&item)?), name);
        }
    }
    Ok(names)
}

// ---- over the cable ------------------------------------------------------------

/// The code for luminance. It is asked for directly, and not through
/// `GetMonitorBrightness`: that one first demands a list of abilities, which many
/// monitors that do obey this code never send.
const LUMINANCE: u8 = 0x10;

struct Monitor(HANDLE);

impl Monitor {
    /// The current value and the largest.
    ///
    /// The first question after a monitor wakes up is often lost, and one that
    /// has no DDC/CI at all fails three times within a moment.
    fn brightness(&self) -> Option<(u32, u32)> {
        (0..3).find_map(|_| {
            let (mut current, mut maximum) = (0, 0);
            // SAFETY: the handle is open, and both numbers are locals.
            let answered = unsafe {
                GetVCPFeatureAndVCPFeatureReply(
                    self.0,
                    LUMINANCE,
                    None,
                    &raw mut current,
                    Some(&raw mut maximum),
                )
            };
            let answer = (answered != 0 && maximum > 0).then_some((current, maximum));
            if answer.is_none() {
                std::thread::sleep(Duration::from_millis(40));
            }
            answer
        })
    }

    fn set_brightness(&self, level: u32) -> Result<()> {
        // SAFETY: the handle is open.
        if unsafe { SetVCPFeature(self.0, LUMINANCE, level) } != 0 {
            Ok(())
        } else {
            Err(Error::from_thread())
        }
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of an open handle.
        let _ = unsafe { DestroyPhysicalMonitor(self.0) };
    }
}

/// The screens behind one of Windows' displays, more than one if they show the
/// same: the device's name, the number Windows gives the display, and the way to it.
fn physical(display: HMONITOR) -> Vec<(String, u32, Monitor)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of_u32::<MONITORINFOEXW>();
    let mut screens = Vec::new();
    // SAFETY: the structure says how large it is, and the list is as long as
    // Windows asked for.
    let read = unsafe {
        let info: *mut MONITORINFOEXW = &raw mut info;
        let mut count = 0;
        GetMonitorInfoW(display, info.cast::<MONITORINFO>())
            .ok()
            .and_then(|()| {
                GetNumberOfPhysicalMonitorsFromHMONITOR(display, &raw mut count)?;
                screens.resize(count as usize, PHYSICAL_MONITOR::default());
                GetPhysicalMonitorsFromHMONITOR(display, &mut screens)
            })
    };
    if read.is_err() {
        return Vec::new();
    }
    let number = display_number(&text(&info.szDevice));
    let device = |index| {
        const INTERFACE_NAME: u32 = 1;
        let mut device = DISPLAY_DEVICEW {
            cb: size_of_u32::<DISPLAY_DEVICEW>(),
            ..Default::default()
        };
        // SAFETY: the name ends in a zero, and the structure says how large it is.
        let found = unsafe {
            EnumDisplayDevicesW(
                PCWSTR(info.szDevice.as_ptr()),
                index,
                &raw mut device,
                INTERFACE_NAME,
            )
        };
        if found.as_bool() {
            text(&device.DeviceID)
        } else {
            String::new()
        }
    };
    (0..)
        .zip(screens)
        .map(|(index, screen)| (device(index), number, Monitor(screen.hPhysicalMonitor)))
        .collect()
}

/// A text in a field of fixed length.
fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&unit| unit == 0).unwrap_or(units.len());
    String::from_utf16_lossy(units.get(..end).unwrap_or_default())
}

// ---- WMI -----------------------------------------------------------------------

#[derive(Clone)]
struct Wmi(IWbemServices);

impl Wmi {
    fn connect() -> Result<Self> {
        let none = BSTR::new();
        // SAFETY: plain calls; the strings outlive them.
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let services =
                locator.ConnectServer(&BSTR::from(r"root\wmi"), &none, &none, &none, 0, &none, None)?;
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            Ok(Self(services))
        }
    }

    fn all(&self, class: &str) -> Result<Vec<IWbemClassObject>> {
        let mut found = Vec::new();
        // SAFETY: the strings outlive the call; every object is owned by exactly
        // one wrapper.
        unsafe {
            let answers = self.0.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(format!("SELECT * FROM {class}")),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            loop {
                let (mut next, mut count) = ([None], 0);
                // The end of the list is a success of another kind.
                let result = answers.Next(WBEM_INFINITE, &mut next, &raw mut count);
                match next {
                    [Some(object)] if result == S_OK => found.push(object),
                    _ => {
                        result.ok()?;
                        return Ok(found);
                    }
                }
            }
        }
    }

    fn set_brightness(&self, path: &BSTR, level: u8) -> Result<()> {
        let method = w!("WmiSetBrightness");
        let (mut class, mut parameters) = (None, None);
        // SAFETY: every out value is a local, and the values outlive the calls
        // that read them.
        unsafe {
            self.0.GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                WBEM_GENERIC_FLAG_TYPE::default(),
                None,
                Some(&raw mut class),
                None,
            )?;
            let class: IWbemClassObject = class.ok_or_else(Error::empty)?;
            class.GetMethod(method, 0, &raw mut parameters, std::ptr::null_mut())?;
            let parameters = parameters.ok_or_else(Error::empty)?.SpawnInstance(0)?;
            // In seconds: how long the change may take.
            parameters.Put(w!("Timeout"), 0, &VARIANT::from(1i32), 0)?;
            parameters.Put(w!("Brightness"), 0, &VARIANT::from(level), 0)?;
            self.0.ExecMethod(
                path,
                &BSTR::from_wide(method.as_wide()),
                WBEM_GENERIC_FLAG_TYPE::default(),
                None,
                &parameters,
                None,
                None,
            )
        }
    }
}

fn value(object: &IWbemClassObject, name: PCWSTR) -> Result<VARIANT> {
    let mut value = VARIANT::default();
    // SAFETY: the name ends in a zero, and the value is a local.
    unsafe { object.Get(name, 0, &raw mut value, None, None)? };
    Ok(value)
}

fn instance_name(object: &IWbemClassObject) -> Result<String> {
    let name: BSTR = (&value(object, w!("InstanceName"))?).try_into()?;
    Ok(HSTRING::from_wide(&name).to_string_lossy())
}

/// A list of numbers. WMI has bytes as they are, and larger ones in 32 bits.
fn numbers(list: &VARIANT) -> Vec<i32> {
    // SAFETY: the type says which field is in use, and how large the elements
    // are; the bounds are the array's own.
    unsafe {
        let content = &list.Anonymous.Anonymous;
        let is_bytes = content.vt == VT_ARRAY | VT_UI1;
        if !is_bytes && content.vt != VT_ARRAY | VT_I4 {
            return Vec::new();
        }
        let array = content.Anonymous.parray;
        let (Ok(from), Ok(to)) = (SafeArrayGetLBound(array, 1), SafeArrayGetUBound(array, 1)) else {
            return Vec::new();
        };
        let element = |index: i32| {
            let (mut byte, mut number) = (0u8, 0i32);
            if is_bytes {
                SafeArrayGetElement(array, &raw const index, (&raw mut byte).cast()).ok()?;
                return Some(byte.into());
            }
            SafeArrayGetElement(array, &raw const index, (&raw mut number).cast()).ok()?;
            Some(number)
        };
        (from..=to).filter_map(element).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::background::Com;

    /// Changes nothing that can be seen: every display is told to be as bright
    /// as it says it is.
    #[test]
    #[ignore = "depends on the computer; prints what is there"]
    fn displays_of_this_computer() {
        let _com = Com::start().unwrap();
        std::thread::spawn(|| {
            for display in find() {
                let set = display.percent.map(|percent| display.set(percent));
                println!(
                    "{} | {} | {:?} | {set:?}",
                    display.name, display.detail, display.percent
                );
                assert!(matches!(set, None | Some(Ok(()))));
            }
        })
        .join()
        .unwrap();
    }
}
