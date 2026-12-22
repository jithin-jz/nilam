//! The user's own part of the registry.
#![expect(unsafe_code, reason = "the registry is only reachable through FFI")]

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_ANY, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows::core::{HSTRING, Result};

/// A value of any type, as it is stored. `None` if there is none.
pub fn read(key: &str, name: &str) -> Option<Vec<u8>> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let read = |buffer: Option<&mut [u8]>| {
        let (data, mut size) = match buffer {
            Some(buffer) => (
                Some(buffer.as_mut_ptr().cast()),
                u32::try_from(buffer.len()).ok()?,
            ),
            None => (None, 0),
        };
        // SAFETY: the names outlive the call, and the buffer's size goes along.
        let result = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                &name,
                RRF_RT_ANY,
                None,
                data,
                Some(&raw mut size),
            )
        };
        (result == ERROR_SUCCESS).then_some(size as usize)
    };
    let mut value = vec![0; read(None)?];
    // A text may come out shorter than was said.
    let size = read(Some(&mut value))?;
    value.truncate(size);
    Some(value)
}

pub fn read_number(key: &str, name: &str) -> Option<u32> {
    read(key, name)?.try_into().map(u32::from_le_bytes).ok()
}

/// Makes the key if there is none.
pub fn write_text(key: &str, name: &str, text: &str) -> Result<()> {
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    // SAFETY: the names and the text outlive the call, and the size goes along.
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            REG_SZ.0,
            Some(bytes.as_ptr().cast()),
            u32::try_from(bytes.len()).unwrap_or_default(),
        )
    }
    .ok()
}

/// That there is no such value is fine.
pub fn delete(key: &str, name: &str) -> Result<()> {
    // SAFETY: the names outlive the call.
    let result: WIN32_ERROR =
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    result.ok()
}

/// A key of its own for one test, gone afterwards.
#[cfg(test)]
pub struct TestKey(pub String);

#[cfg(test)]
impl TestKey {
    pub fn new(name: &str) -> Self {
        Self(format!(r"Software\Nilam.Test.{}.{name}", std::process::id()))
    }
}

#[cfg(test)]
impl Drop for TestKey {
    fn drop(&mut self) {
        use windows::Win32::System::Registry::RegDeleteTreeW;
        // SAFETY: the name outlives the call, and is the test's own.
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.0)) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_come_back_as_they_were_stored() {
        let key = TestKey::new("values");
        assert_eq!(read(&key.0, "x"), None);
        delete(&key.0, "x").unwrap();
        write_text(&key.0, "x", "é").unwrap();
        assert_eq!(read(&key.0, "x"), Some(vec![0xe9, 0, 0, 0]));
        assert_eq!(read_number(&key.0, "x"), Some(0xe9));
        delete(&key.0, "x").unwrap();
        assert_eq!(read(&key.0, "x"), None);
    }
}
