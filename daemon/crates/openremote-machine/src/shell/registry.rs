//! Text values from the Windows registry.
#![allow(unsafe_code)]

use std::ptr;

use windows_sys::Win32::System::Registry::{HKEY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW};
pub(crate) use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

/// A whole-number value.
pub(super) fn number(root: HKEY, key: &str, name: &str) -> Option<u32> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (key, name) = (wide(key), wide(name));
    let mut value = 0u32;
    let mut bytes = 4u32;
    // SAFETY: the names end in a zero, and the value has the size passed.
    let status = unsafe {
        RegGetValueW(
            root,
            key.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_DWORD,
            ptr::null_mut(),
            (&raw mut value).cast(),
            &mut bytes,
        )
    };
    (status == 0).then_some(value)
}

/// A text value with its `%VARIABLES%` filled in.
pub(crate) fn text(root: HKEY, key: &str, name: &str) -> Option<String> {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (key, name) = (wide(key), wide(name));
    let mut buffer = vec![0u16; 4096];
    loop {
        let mut bytes = u32::try_from(buffer.len() * 2).ok()?;
        // SAFETY: the names end in a zero, and the buffer's real size is
        // passed with it.
        let status = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        match status {
            0 => {
                let end = buffer.iter().position(|unit| *unit == 0)?;
                return Some(String::from_utf16_lossy(&buffer[..end]));
            }
            // ERROR_MORE_DATA
            234 if buffer.len() < 1 << 20 => buffer.resize(buffer.len() * 2, 0),
            _ => return None,
        }
    }
}
