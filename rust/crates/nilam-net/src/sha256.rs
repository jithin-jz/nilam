#![expect(
    unsafe_code,
    reason = "Windows' own hash functions are only reachable through FFI"
)]

use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

/// # Errors
/// In words, if Windows cannot do it.
pub fn sha256(content: &[u8]) -> Result<[u8; 32], String> {
    let mut hash = [0; 32];
    // SAFETY: both slices know their length, and the algorithm makes 32 bytes.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, content, &mut hash) }
        .ok()
        .map(|()| hash)
        .map_err(|error| format!("could not make a checksum: {}", error.message()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_standards_own_example() {
        let hash = sha256(b"abc").unwrap();
        assert_eq!(hash[..4], [0xba, 0x78, 0x16, 0xbf]);
        assert_eq!(hash[28..], [0xf2, 0x00, 0x15, 0xad]);
    }
}
