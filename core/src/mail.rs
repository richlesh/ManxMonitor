//! A new email in the user's own email program, with a file attached, for
//! Help > Send Diagnostic Report. Nothing is sent: the user checks the
//! message and sends it.
//!
//! * macOS: the "compose email" sharing service, which uses the default
//!   email program (Mail, Outlook, ...). Call it on the main thread.
//! * Windows: Simple MAPI (`MAPISendMailW`), which classic Outlook,
//!   Thunderbird and other desktop clients provide. It shows the message
//!   and returns when the user sends or closes it, so call it off the UI
//!   thread.
//! * Linux: Thunderbird's own `-compose` when it is the default email
//!   program (`xdg-email` hands it a `mailto:` link, and Thunderbird drops
//!   attachments from those), else `xdg-email --attach` (Evolution, KMail,
//!   Claws Mail).
//!
//! When none of these works, [`fallback`] opens a `mailto:` message (which
//! can't carry an attachment) and shows the file so the user can attach it.

use std::path::Path;

/// A new email to `to` with `file` attached. `Err` says why not.
pub fn compose(to: &str, subject: &str, body: &str, file: &Path) -> Result<(), String> {
    os::compose(to, subject, body, file)
}

/// A `mailto:` message (no attachment) and the file shown in the file
/// manager, so the user can attach it. `Err` when neither could be opened.
pub fn fallback(to: &str, subject: &str, body: &str, file: &Path) -> Result<(), String> {
    let mailto = mailto_url(to, subject, body);
    let a = open(&mailto);
    let b = reveal(file);
    match (a, b) {
        (Err(e), Err(_)) => Err(e),
        _ => Ok(()),
    }
}

/// Show `file` in the file manager (selected where the OS can).
pub fn reveal(file: &Path) -> Result<(), String> {
    let f = file.to_string_lossy().into_owned();
    #[cfg(target_os = "macos")]
    return spawn("open", &["-R", &f]);
    #[cfg(target_os = "windows")]
    return spawn("explorer.exe", &[&format!("/select,{f}")]);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let dir = file.parent().map(|d| d.to_string_lossy().into_owned());
        spawn("xdg-open", &[dir.as_deref().unwrap_or(&f)])
    }
}

/// Open a URL with the default program.
fn open(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return spawn("open", &[url]);
    #[cfg(target_os = "windows")]
    return spawn("rundll32.exe", &["url.dll,FileProtocolHandler", url]);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    spawn("xdg-open", &[url])
}

#[allow(dead_code)]
fn spawn(program: &str, args: &[&str]) -> Result<(), String> {
    std::process::Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{program}: {e}"))
}

/// `mailto:to?subject=…&body=…`, percent-encoded (RFC 6068).
pub fn mailto_url(to: &str, subject: &str, body: &str) -> String {
    format!(
        "mailto:{}?subject={}&body={}",
        encode(to, b"@."),
        encode(subject, b""),
        encode(&body.replace('\n', "\r\n"), b"")
    )
}

fn encode(s: &str, keep: &[u8]) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) || keep.contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(target_os = "macos")]
mod os {
    use std::path::Path;

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSSharingService, NSSharingServiceNameComposeEmail};
    use objc2_foundation::{NSArray, NSString, NSURL};

    pub fn compose(to: &str, subject: &str, body: &str, file: &Path) -> Result<(), String> {
        unsafe {
            let service = NSSharingService::sharingServiceNamed(NSSharingServiceNameComposeEmail)
                .ok_or("there is no email sharing service")?;
            service.setRecipients(Some(&NSArray::from_vec(vec![NSString::from_str(to)])));
            service.setSubject(Some(&NSString::from_str(subject)));
            let url = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
            let body = NSString::from_str(body);
            let items: Retained<NSArray<AnyObject>> = NSArray::from_vec(vec![
                Retained::cast::<AnyObject>(body),
                Retained::cast::<AnyObject>(url),
            ]);
            if !service.canPerformWithItems(Some(&items)) {
                return Err("no email program is set up".into());
            }
            service.performWithItems(&items);
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
mod os {
    use std::path::Path;

    use windows::core::{s, w, PWSTR};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows::Win32::System::Mapi::{
        MapiFileDescW, MapiMessageW, MapiRecipDescW, LPMAPISENDMAILW, MAPI_DIALOG, MAPI_LOGON_UI,
        MAPI_TO, MAPI_USER_ABORT, SUCCESS_SUCCESS,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn compose(to: &str, subject: &str, body: &str, file: &Path) -> Result<(), String> {
        let send: LPMAPISENDMAILW = unsafe {
            let lib = LoadLibraryW(w!("mapi32.dll")).map_err(|e| format!("no MAPI: {e}"))?;
            std::mem::transmute(GetProcAddress(lib, s!("MAPISendMailW")))
        };
        let send = send.ok_or("no MAPISendMailW")?;
        let (mut to_w, mut addr_w) = (wide(to), wide(&format!("SMTP:{to}")));
        let (mut subject_w, mut body_w) = (wide(subject), wide(&body.replace('\n', "\r\n")));
        let mut path_w = wide(&file.to_string_lossy());
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
        let mut name_w = wide(name.as_deref().unwrap_or("report.txt"));
        let mut recip = MapiRecipDescW {
            ulRecipClass: MAPI_TO,
            lpszName: PWSTR(to_w.as_mut_ptr()),
            lpszAddress: PWSTR(addr_w.as_mut_ptr()),
            ..Default::default()
        };
        let mut attachment = MapiFileDescW {
            nPosition: u32::MAX,
            lpszPathName: PWSTR(path_w.as_mut_ptr()),
            lpszFileName: PWSTR(name_w.as_mut_ptr()),
            ..Default::default()
        };
        let message = MapiMessageW {
            lpszSubject: PWSTR(subject_w.as_mut_ptr()),
            lpszNoteText: PWSTR(body_w.as_mut_ptr()),
            nRecipCount: 1,
            lpRecips: &mut recip,
            nFileCount: 1,
            lpFiles: &mut attachment,
            ..Default::default()
        };
        // Shows the message; returns once it is sent or closed.
        let r = unsafe { send(0, 0, &message, MAPI_DIALOG | MAPI_LOGON_UI, 0) };
        match r {
            SUCCESS_SUCCESS | MAPI_USER_ABORT => Ok(()),
            e => Err(format!(
                "the email program didn't take the message (MAPI error {e})"
            )),
        }
    }
}

/// Thunderbird's `-compose` argument. Its values are in single quotes, so
/// any in the text become typographic ones; `format=2` is plain text, which
/// keeps the body's line breaks.
pub fn thunderbird_compose(to: &str, subject: &str, body: &str, file: &Path) -> String {
    let q = |s: &str| s.replace('\'', "\u{2019}");
    let path = file.to_string_lossy();
    let url = format!("file://{}", encode(&path, b"/"));
    format!(
        "to='{}',subject='{}',body='{}',attachment='{}',format=2",
        q(to),
        q(subject),
        q(body),
        url
    )
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod os {
    use std::path::Path;
    use std::process::Command;

    /// Whether the default `mailto:` handler is Thunderbird.
    fn thunderbird_is_default() -> bool {
        Command::new("xdg-mime")
            .args(["query", "default", "x-scheme-handler/mailto"])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .to_ascii_lowercase()
                    .contains("thunderbird")
            })
            .unwrap_or(false)
    }

    /// Start Thunderbird with a new message: the installed program, else
    /// the Flatpak.
    fn thunderbird(arg: &str) -> Result<(), String> {
        let tries: [(&str, &[&str]); 3] = [
            ("thunderbird", &[]),
            ("betterbird", &[]),
            ("flatpak", &["run", "org.mozilla.Thunderbird"]),
        ];
        let mut last = String::new();
        for (program, pre) in tries {
            match Command::new(program)
                .args(pre)
                .args(["-compose", arg])
                .spawn()
            {
                Ok(_) => return Ok(()),
                Err(e) => last = format!("{program}: {e}"),
            }
        }
        Err(last)
    }

    pub fn compose(to: &str, subject: &str, body: &str, file: &Path) -> Result<(), String> {
        if thunderbird_is_default() {
            return thunderbird(&super::thunderbird_compose(to, subject, body, file));
        }
        let status = Command::new("xdg-email")
            .arg("--subject")
            .arg(subject)
            .arg("--body")
            .arg(body)
            .arg("--attach")
            .arg(file)
            .arg(to)
            .status()
            .map_err(|e| format!("xdg-email: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("xdg-email failed ({status})"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thunderbird_gets_a_plain_text_message_with_the_file() {
        let a = thunderbird_compose(
            "support@glowingcat.com",
            "Report",
            "ManxMonitor's graphs, one\ntwo",
            Path::new("/home/me/Downloads/My Report.txt"),
        );
        assert_eq!(
            a,
            "to='support@glowingcat.com',subject='Report',\
             body='ManxMonitor\u{2019}s graphs, one\ntwo',\
             attachment='file:///home/me/Downloads/My%20Report.txt',format=2"
        );
    }

    #[test]
    fn mailto_urls_are_percent_encoded() {
        assert_eq!(
            mailto_url("support@glowingcat.com", "A & B", "Line 1\nLine 2"),
            "mailto:support@glowingcat.com?subject=A%20%26%20B&body=Line%201%0D%0ALine%202"
        );
    }
}
