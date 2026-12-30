//! Help > Send Diagnostic Report: write a report of the machine and of
//! every reading source, save it, and open a new email to support with it
//! attached. The user sees the message and sends it; nothing goes out by
//! itself.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use manxmonitor_core::{diagnostics, mail, Sampler};
use slint::ComponentHandle;

use crate::app::MainWindow;

pub const SUPPORT: &str = "support@glowingcat.com";
const SUBJECT: &str = "ManxMonitor diagnostic report";

pub fn init(w: &MainWindow) {
    let weak = w.as_weak();
    w.on_send_diagnostics(move || {
        let Some(w) = weak.upgrade() else {
            return;
        };
        if w.get_notice_busy() {
            return;
        }
        notice(
            &w,
            "Preparing the Diagnostic Report",
            "ManxMonitor is reading this computer. This takes a few seconds.",
            true,
        );
        w.set_notice_has_file(false);
        let weak = weak.clone();
        // The tests' stand-in home folder, if any, for the new thread too.
        let home = glowingcat_rust_kit::paths::home_override();
        std::thread::spawn(move || {
            glowingcat_rust_kit::paths::set_home_for_thread(home);
            let saved = write_report();
            let _ = weak.upgrade_in_event_loop(move |w| match saved {
                Ok(path) => send(&w, path),
                Err(e) => notice(
                    &w,
                    "The Report Couldn't Be Saved",
                    &format!("ManxMonitor couldn't save the diagnostic report: {e}"),
                    false,
                ),
            });
        });
    });

    let weak = w.as_weak();
    w.on_notice_ok(move || {
        if let Some(w) = weak.upgrade() {
            w.set_show_notice(false);
        }
    });
    w.on_notice_show_file(move || {
        let path = REPORT.with(|r| r.borrow().clone());
        if let Some(p) = path {
            let _ = mail::reveal(&p);
        }
    });
}

thread_local! {
    /// The last report saved, for Show Report.
    static REPORT: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

fn notice(w: &MainWindow, title: &str, text: &str, busy: bool) {
    w.set_notice_title(title.into());
    w.set_notice_text(text.into());
    w.set_notice_busy(busy);
    w.set_show_notice(true);
}

/// Sample the machine twice (rates and busy times are measured between
/// two), write the report and save it. Off the UI thread: it takes a second
/// or more.
fn write_report() -> Result<PathBuf, String> {
    let mut sampler = Sampler::new(5);
    std::thread::sleep(Duration::from_millis(1100));
    let snapshot = sampler.sample();
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let text = diagnostics::report(
        "ManxMonitor",
        env!("CARGO_PKG_VERSION"),
        &snapshot,
        &diagnostics::utc_time(secs),
    );
    let path = folder().join(file_name(secs));
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Downloads, else Desktop, else the temporary folder.
fn folder() -> PathBuf {
    let home = glowingcat_rust_kit::paths::home();
    ["Downloads", "Desktop"]
        .iter()
        .map(|d| home.join(d))
        .find(|d| d.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// `ManxMonitor-Diagnostics-2026-12-30-102036.txt` (UTC).
fn file_name(secs: u64) -> String {
    let t = diagnostics::utc_time(secs); // 2026-12-30 10:20:36 UTC
    let stamp = t
        .trim_end_matches(" UTC")
        .replace(' ', "-")
        .replace(':', "");
    format!("ManxMonitor-Diagnostics-{stamp}.txt")
}

fn body(path: &Path, attached: bool) -> String {
    let file = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let attach = if attached {
        format!("The diagnostic report ({file}) is attached.")
    } else {
        format!(
            "Please attach the diagnostic report, {file}, saved in {}.",
            path.parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        )
    };
    format!(
        "Hello,\n\nSome of ManxMonitor's graphs read n/a on my computer. {attach}\n\n\
         Which graphs, and what I was doing:\n\n"
    )
}

/// Open the email with the report attached, or the fallback, and say what
/// happened.
fn send(w: &MainWindow, path: PathBuf) {
    REPORT.with(|r| *r.borrow_mut() = Some(path.clone()));
    w.set_notice_has_file(true);
    let shown = path.display().to_string();
    #[cfg(not(target_os = "macos"))]
    let shown_now = shown.clone();
    let done = move |w: &MainWindow, result: Result<(), String>, path: &Path| match result {
        Ok(()) => notice(
            w,
            "Diagnostic Report Ready",
            &format!(
                "Your email program has a new message to {SUPPORT} with the report \
                 attached. Check the message, add which graphs read n/a, and send it. \
                 Nothing is sent until you send it.\n\nThe report is saved at {shown}."
            ),
            false,
        ),
        Err(why) => {
            let opened = mail::fallback(SUPPORT, SUBJECT, &body(path, false), path).is_ok();
            let text = if opened {
                format!(
                    "ManxMonitor couldn't attach the report itself ({why}). It opened a new \
                     message to {SUPPORT} and showed the report: attach {shown} to the \
                     message and send it."
                )
            } else {
                format!(
                    "ManxMonitor couldn't open your email program ({why}). Please email \
                     {SUPPORT} and attach the report, saved at {shown}."
                )
            };
            notice(w, "Attach the Diagnostic Report", &text, false);
        }
    };

    // macOS: the sharing service runs on the main thread (this one).
    #[cfg(target_os = "macos")]
    {
        let r = mail::compose(SUPPORT, SUBJECT, &body(&path, true), &path);
        done(w, r, &path);
    }
    // Elsewhere the email program may keep the call until the message is
    // sent or closed, so wait for it on another thread.
    #[cfg(not(target_os = "macos"))]
    {
        notice(
            w,
            "Diagnostic Report Ready",
            &format!(
                "Opening a new message to {SUPPORT} with the report attached in your \
                 email program.\n\nThe report is saved at {shown_now}."
            ),
            false,
        );
        let weak = w.as_weak();
        std::thread::spawn(move || {
            let r = mail::compose(SUPPORT, SUBJECT, &body(&path, true), &path);
            // Success needs no second notice; the first says it all.
            if r.is_err() {
                let _ = weak.upgrade_in_event_loop(move |w| done(&w, r, &path));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_are_named_by_the_time_they_were_made() {
        assert_eq!(
            file_name(1_798_626_036),
            "ManxMonitor-Diagnostics-2026-12-30-102036.txt"
        );
    }

    #[test]
    fn the_message_says_where_the_report_is() {
        let p = Path::new("/home/me/Downloads/r.txt");
        assert!(body(p, true).contains("(r.txt) is attached"));
        let b = body(p, false);
        assert!(
            b.contains("attach the diagnostic report, r.txt, saved in /home/me/Downloads"),
            "{b}"
        );
    }

    #[test]
    fn a_report_is_written_to_a_file() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir(home.path().join("Downloads")).unwrap();
        glowingcat_rust_kit::paths::set_home_for_thread(Some(home.path().to_path_buf()));
        let path = write_report().unwrap();
        glowingcat_rust_kit::paths::set_home_for_thread(None);
        assert_eq!(path.parent(), Some(home.path().join("Downloads").as_path()));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(&format!(
            "ManxMonitor {} diagnostic report",
            env!("CARGO_PKG_VERSION")
        )));
        assert!(text.contains("== Checklist ([x] = reads n/a) =="));
    }
}
