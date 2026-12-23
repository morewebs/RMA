//! What the standard library leaves out: which folder a path really is, and
//! the permissions a file has of its own on Windows.

pub(super) use platform::{identity, same_access};

#[cfg(unix)]
mod platform {
    use std::fs;
    use std::io;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;

    /// The same for every path that leads to one file or folder.
    pub fn identity(path: &Path) -> Option<(u64, u64)> {
        let meta = fs::metadata(path).ok()?;
        Some((meta.dev(), meta.ino()))
    }

    /// The copy itself brings the mode along, so nothing is needed first.
    pub fn same_access(_: &Path, _: &Path) -> io::Result<bool> {
        Ok(true)
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod platform {
    use std::fs::OpenOptions;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GetFileSecurityW, GetSecurityDescriptorLength,
        SE_DACL_AUTO_INHERIT_REQ, SetFileSecurityW, SetSecurityDescriptorControl,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
    };

    /// The same for every path that leads to one file or folder, a network
    /// share of this computer included.
    pub fn identity(path: &Path) -> Option<(u64, u64)> {
        // No access is asked for, so a file in use can be looked at as well.
        let file = OpenOptions::new()
            .access_mode(0)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .ok()?;
        let mut about = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open, and the call only fills the struct.
        let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut about) };
        let index = (u64::from(about.nFileIndexHigh) << 32) | u64::from(about.nFileIndexLow);
        // Some servers have no ids and say 0.
        (read != 0 && index != 0).then_some((u64::from(about.dwVolumeSerialNumber), index))
    }

    /// Makes `temp`, still empty, with the permissions of `path`. False when
    /// that cannot be done.
    pub fn same_access(path: &Path, temp: &Path) -> io::Result<bool> {
        drop(OpenOptions::new().write(true).create_new(true).open(temp)?);
        let (path, name) = (wide(path), wide(temp));
        let (Ok(wanted), Ok(own)) = (dacl(&path), dacl(&name)) else {
            return Ok(false);
        };
        if own == wanted {
            return Ok(true);
        }
        let took = set_dacl(&name, &wanted).is_ok() && dacl(&name).is_ok_and(|now| now == wanted);
        // It has to be renamed, or removed again when something fails.
        if took && OpenOptions::new().access_mode(DELETE).open(temp).is_ok() {
            return Ok(true);
        }
        let _ = set_dacl(&name, &own);
        Ok(false)
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// Who may do what with a file, as a security descriptor. It says too
    /// whether the folder's permissions are kept out.
    fn dacl(path: &[u16]) -> io::Result<Vec<u32>> {
        let mut room = vec![0_u32; 256];
        loop {
            let size = (room.len() * 4) as u32;
            let mut need = 0;
            // SAFETY: the path ends in a zero, and the buffer has the size
            // that is passed with it. Its length is read only once filled.
            unsafe {
                let into = room.as_mut_ptr().cast();
                if GetFileSecurityW(
                    path.as_ptr(),
                    DACL_SECURITY_INFORMATION,
                    into,
                    size,
                    &mut need,
                ) != 0
                {
                    let length = GetSecurityDescriptorLength(into) as usize;
                    room.truncate(length.div_ceil(4));
                    return Ok(room);
                }
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) || need <= size {
                return Err(error);
            }
            room = vec![0; (need as usize).div_ceil(4)];
        }
    }

    fn set_dacl(path: &[u16], dacl: &[u32]) -> io::Result<()> {
        let mut dacl = dacl.to_vec();
        let whole = dacl.as_mut_ptr().cast();
        // SAFETY: the path ends in a zero, and the descriptor is a copy of one
        // the system filled, which outlives both calls.
        let set = unsafe {
            // Without this mark the system forgets which entries came from
            // the folder.
            SetSecurityDescriptorControl(whole, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERIT_REQ)
                != 0
                && SetFileSecurityW(path.as_ptr(), DACL_SECURITY_INFORMATION, whole) != 0
        };
        if set {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}
