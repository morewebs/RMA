//! Bytes sealed for this user before they reach the disk: DPAPI on Windows,
//! unchanged elsewhere, where the owner-only file ([`crate::fsx`]) protects
//! them.

#[cfg(windows)]
const ERROR: &str = "could not use this computer's protected storage";

#[cfg(not(windows))]
pub fn seal(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

#[cfg(not(windows))]
pub fn open(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

#[cfg(windows)]
pub fn seal(data: &[u8]) -> Result<Vec<u8>, String> {
    transform(data, true)
}

#[cfg(windows)]
pub fn open(data: &[u8]) -> Result<Vec<u8>, String> {
    transform(data, false)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn transform(data: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(data.len()).map_err(|_| ERROR)?,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };
    // DPAPI allocates the output; it is copied, wiped and released here. The
    // input stays borrowed for the whole call and is never written to.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return Err(ERROR.to_string());
        }
        let result = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let bytes = result.to_vec();
        result.fill(0);
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_bytes_open_again() {
        let sealed = seal(b"fake-key").unwrap();
        assert_eq!(open(&sealed).unwrap(), b"fake-key");
        #[cfg(windows)]
        assert!(!sealed.windows(8).any(|window| window == b"fake-key"));
    }

    #[cfg(windows)]
    #[test]
    fn bytes_that_were_never_sealed_do_not_open() {
        assert!(open(b"plain").is_err());
    }
}
