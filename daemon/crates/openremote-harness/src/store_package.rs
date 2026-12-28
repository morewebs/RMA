//! Where Windows keeps an app that came from the Microsoft Store. The folder
//! carries the app's version in its name and cannot be listed by a user, so
//! Windows is asked for it.
#![allow(unsafe_code)]

use std::path::PathBuf;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::Storage::Packaging::Appx::{
    GetPackagePathByFullName, GetPackagesByPackageFamily,
};

/// The folders of the packages in `family` (`OpenAI.Codex_2p2nqsd0c76g0`)
/// that this user has. Empty when there are none.
pub fn store_package_dirs(family: &str) -> Vec<PathBuf> {
    let family: Vec<u16> = family.encode_utf16().chain([0]).collect();
    let (mut count, mut length) = (0u32, 0u32);
    // SAFETY: `family` ends in a null, and without buffers the call only
    // writes the two sizes.
    unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            null_mut(),
            &mut length,
            null_mut(),
        );
    }
    if count == 0 || length == 0 {
        return Vec::new();
    }
    let mut names = vec![null_mut(); count as usize];
    let mut buffer = vec![0u16; length as usize];
    // SAFETY: both buffers have the sizes that are passed with them.
    let status = unsafe {
        GetPackagesByPackageFamily(
            family.as_ptr(),
            &mut count,
            names.as_mut_ptr(),
            &mut length,
            buffer.as_mut_ptr(),
        )
    };
    if status != ERROR_SUCCESS {
        return Vec::new();
    }
    buffer
        .split(|unit| *unit == 0)
        .filter(|name| !name.is_empty())
        .filter_map(package_dir)
        .collect()
}

fn package_dir(full_name: &[u16]) -> Option<PathBuf> {
    let name: Vec<u16> = full_name.iter().copied().chain([0]).collect();
    let mut length = 0u32;
    // SAFETY: `name` ends in a null, and without a buffer the call only
    // writes the size.
    unsafe { GetPackagePathByFullName(name.as_ptr(), &mut length, null_mut()) };
    if length == 0 {
        return None;
    }
    let mut path = vec![0u16; length as usize];
    // SAFETY: `path` has the size that is passed with it.
    let status = unsafe { GetPackagePathByFullName(name.as_ptr(), &mut length, path.as_mut_ptr()) };
    if status != ERROR_SUCCESS {
        return None;
    }
    let end = path.iter().position(|unit| *unit == 0)?;
    Some(PathBuf::from(String::from_utf16(&path[..end]).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_package_nobody_has_is_nowhere() {
        assert!(store_package_dirs("RMA.NoSuchApp_2p2nqsd0c76g0").is_empty());
        assert!(store_package_dirs("not a family name").is_empty());
    }
}
