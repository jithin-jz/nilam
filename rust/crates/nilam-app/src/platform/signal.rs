//! Named objects other Nilam processes find this one by.
#![expect(unsafe_code, reason = "named events and mutexes are Win32 handles")]

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, OpenEventW, SetEvent,
};
use windows::core::{HSTRING, Result};

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of an open handle.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// An event that wakes one waiter each time it is set.
pub struct Event(Handle);

impl Event {
    pub fn create(name: &str) -> Result<Self> {
        // SAFETY: the name outlives the call; default security.
        unsafe { CreateEventW(None, false, false, &HSTRING::from(name)) }.map(|h| Self(Handle(h)))
    }

    /// Sets the event if some process has it open; that nobody has is not an error.
    pub fn set_existing(name: &str) {
        // SAFETY: the name outlives the call.
        if let Ok(handle) = unsafe { OpenEventW(EVENT_MODIFY_STATE, false, &HSTRING::from(name)) } {
            let event = Handle(handle);
            // SAFETY: the handle is open until `event` is dropped.
            let _ = unsafe { SetEvent(event.0) };
        }
    }

    pub(super) fn handle(&self) -> HANDLE {
        self.0.0
    }
}

/// Held for as long as this process is the one showing the cards.
pub struct SingleInstance(#[expect(dead_code, reason = "held, not read")] Handle);

impl SingleInstance {
    /// `None` when another process already holds it.
    pub fn claim(name: &str) -> Result<Option<Self>> {
        // SAFETY: the name outlives the call; default security.
        let handle = Handle(unsafe { CreateMutexW(None, true, &HSTRING::from(name)) }?);
        // SAFETY: reads this thread's last error, set by the call above.
        let taken = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        Ok(if taken { None } else { Some(Self(handle)) })
    }
}
