//! A dropped file in the computer's own mail app, through Simple MAPI: the app
//! opens a written message with the file attached, and the person sends it
//! there. No account and no key of ours.

use std::ffi::c_void;
use std::path::Path;

pub(crate) const NO_MAIL_APP: &str = "no-mail-app";

/// What MAPI is handed, as UTF-16 with the closing zero.
#[derive(Debug, PartialEq)]
pub(crate) struct Draft {
    recipient: Vec<u16>,
    address: Vec<u16>,
    subject: Vec<u16>,
    body: Vec<u16>,
    path: Vec<u16>,
    name: Vec<u16>,
}

fn wide(text: &str) -> Vec<u16> {
    text.replace('\0', "").encode_utf16().chain([0]).collect()
}

pub(crate) fn draft(to: &str, subject: &str, body: &str, file: &Path) -> Draft {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    Draft {
        recipient: wide(to),
        // Without the prefix some clients look the name up in an address book.
        address: wide(&format!("SMTP:{to}")),
        subject: wide(subject),
        body: wide(body),
        path: wide(&file.to_string_lossy()),
        name: wide(&name),
    }
}

/// MAPI's result: opened, closed unsent by the person, or no client to do it.
fn outcome(code: u32) -> Result<bool, &'static str> {
    match code {
        0 => Ok(true),
        1 => Ok(false),
        _ => Err(NO_MAIL_APP),
    }
}

#[repr(C)]
struct Recipient {
    reserved: u32,
    class: u32,
    name: *const u16,
    address: *const u16,
    id_size: u32,
    id: *mut c_void,
}

#[repr(C)]
struct Attachment {
    reserved: u32,
    flags: u32,
    position: u32,
    path: *const u16,
    name: *const u16,
    kind: *mut c_void,
}

#[repr(C)]
struct Message {
    reserved: u32,
    subject: *const u16,
    text: *const u16,
    kind: *const u16,
    received: *const u16,
    conversation: *const u16,
    flags: u32,
    originator: *const Recipient,
    recipient_count: u32,
    recipients: *const Recipient,
    file_count: u32,
    files: *const Attachment,
}

type Send = unsafe extern "system" fn(usize, usize, *const Message, u32, u32) -> u32;

// Declared here so no windows-crate feature is turned on for two calls.
#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
    fn GetProcAddress(module: usize, name: *const u8) -> *const c_void;
}

/// Opens the message and waits until the mail app has dealt with it. Call on a
/// thread of its own: the compose window is modal.
pub(crate) fn compose(draft: &Draft) -> Result<bool, &'static str> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
    const LOAD_FROM_SYSTEM32: u32 = 0x800;
    const TO: u32 = 1;
    const LOGON_UI: u32 = 1;
    const DIALOG: u32 = 8;

    // SAFETY: the system's own library and its documented entry point.
    let send: Send = unsafe {
        let library = LoadLibraryExW(wide("mapi32.dll").as_ptr(), 0, LOAD_FROM_SYSTEM32);
        if library == 0 {
            return Err(NO_MAIL_APP);
        }
        let entry = GetProcAddress(library, c"MAPISendMailW".as_ptr().cast());
        if entry.is_null() {
            return Err(NO_MAIL_APP);
        }
        std::mem::transmute::<*const c_void, Send>(entry)
    };
    let recipient = Recipient {
        reserved: 0,
        class: TO,
        name: draft.recipient.as_ptr(),
        address: draft.address.as_ptr(),
        id_size: 0,
        id: std::ptr::null_mut(),
    };
    let attachment = Attachment {
        reserved: 0,
        flags: 0,
        // Not placed inside the text.
        position: u32::MAX,
        path: draft.path.as_ptr(),
        name: draft.name.as_ptr(),
        kind: std::ptr::null_mut(),
    };
    let message = Message {
        reserved: 0,
        subject: draft.subject.as_ptr(),
        text: draft.body.as_ptr(),
        kind: std::ptr::null(),
        received: std::ptr::null(),
        conversation: std::ptr::null(),
        flags: 0,
        originator: std::ptr::null(),
        recipient_count: 1,
        recipients: &recipient,
        file_count: 1,
        files: &attachment,
    };
    // SAFETY: every pointer in the message outlives the call, and COM is set up
    // and taken down on this thread.
    let code = unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let code = send(0, 0, &message, LOGON_UI | DIALOG, 0);
        if com.is_ok() {
            CoUninitialize();
        }
        code
    };
    outcome(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(wide: &[u16]) -> String {
        assert_eq!(wide.last(), Some(&0), "closed with a zero");
        String::from_utf16(&wide[..wide.len() - 1]).unwrap()
    }

    #[test]
    fn the_message_carries_the_address_prefix_and_the_attachment_s_name() {
        let made = draft(
            "a@b.test",
            "Caf\u{e9}",
            "one\0two",
            Path::new("C:/inbox/note (2).txt"),
        );
        assert_eq!(text(&made.address), "SMTP:a@b.test");
        assert_eq!(text(&made.recipient), "a@b.test");
        assert_eq!(text(&made.subject), "Caf\u{e9}");
        assert_eq!(text(&made.body), "onetwo");
        assert_eq!(text(&made.path), "C:/inbox/note (2).txt");
        assert_eq!(text(&made.name), "note (2).txt");
    }

    #[test]
    fn a_closed_compose_window_is_not_an_error_and_a_missing_client_is() {
        assert_eq!(outcome(0), Ok(true));
        assert_eq!(outcome(1), Ok(false));
        assert_eq!(outcome(2), Err(NO_MAIL_APP));
        assert_eq!(outcome(3), Err(NO_MAIL_APP));
    }
}
