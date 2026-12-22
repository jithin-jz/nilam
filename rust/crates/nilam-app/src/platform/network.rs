//! Tells the app when the computer gets on a network.
#![expect(unsafe_code, reason = "the notification is a callback from Windows")]

use std::ffi::c_void;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{
    CancelMibChangeNotify2, MIB_NOTIFICATION_TYPE, MIB_UNICASTIPADDRESS_ROW, MibAddInstance,
    NotifyUnicastIpAddressChange,
};
use windows::Win32::Networking::WinSock::AF_UNSPEC;

use super::window::Waker;

/// Wakes a window whenever the computer is given an address, for as long as
/// this value lives: Wi-Fi came back, a cable was plugged in, a VPN connected.
pub struct NetworkWatch {
    handle: HANDLE,
    /// The callback's context points here.
    waker: *mut Waker,
}

impl NetworkWatch {
    pub fn start(waker: Waker) -> Option<Self> {
        unsafe extern "system" fn changed(
            context: *const c_void,
            _: *const MIB_UNICASTIPADDRESS_ROW,
            what: MIB_NOTIFICATION_TYPE,
        ) {
            if what == MibAddInstance {
                // SAFETY: the waker is freed only after the last call has ended.
                unsafe { *context.cast::<Waker>() }.wake();
            }
        }
        let waker = Box::into_raw(Box::new(waker));
        let mut handle = HANDLE::default();
        // SAFETY: the callback matches, and its context outlives the watch.
        let started = unsafe {
            NotifyUnicastIpAddressChange(
                AF_UNSPEC,
                Some(changed),
                Some(waker.cast_const().cast()),
                0, // Do not call for the addresses it has already.
                &raw mut handle,
            )
        };
        let watch = Self { handle, waker };
        started.is_ok().then_some(watch)
    }
}

impl Drop for NetworkWatch {
    fn drop(&mut self) {
        // SAFETY: cancelling waits for a call that is under way, so nothing uses
        // the waker after that. A handle that was never filled in is null.
        unsafe {
            if !self.handle.is_invalid() {
                let _ = CancelMibChangeNotify2(self.handle);
            }
            drop(Box::from_raw(self.waker));
        }
    }
}
