//! The Storage page: a card for every volume, with a bar of the space used.
//!
//! The volumes come with the sampling thread's updates while the page is on
//! show (network shares can be slow to answer, so they are never read on
//! the UI thread).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use manxmonitor_core::format;
use manxmonitor_core::storage::{Kind, Volume};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::app::{Controller, MainWindow, VolumeInfo};

/// The page number of the Storage page in the window.
pub const PAGE: i32 = 5;

/// Whether the sampling thread should read the volumes.
pub fn wanted(w: &MainWindow) -> bool {
    w.get_page() == PAGE
}

pub fn init(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
    let shared = ctrl.borrow().shared.clone();
    let weak = w.as_weak();
    w.on_storage_opened(move || {
        // Read the volumes with the next sample.
        shared.storage_wanted.store(true, Ordering::Relaxed);
        if let Some(w) = weak.upgrade() {
            if w.get_volumes().row_count() == 0 {
                w.set_storage_status("Reading the volumes…".into());
            }
        }
    });
}

fn card(v: &Volume) -> VolumeInfo {
    let mut detail = vec![v.kind.label().to_string(), v.file_system.clone()];
    // macOS mounts the startup disk's system volume read-only (a sealed
    // snapshot) though the files on it are writable, so it isn't marked.
    if v.read_only && v.kind != Kind::Startup {
        detail.push("read-only".into());
    }
    VolumeInfo {
        name: v.name.clone().into(),
        mount: v.mount.clone().into(),
        detail: detail.join(" · ").into(),
        total: format::bytes(v.total).into(),
        used: format!("{} used", format::bytes(v.used())).into(),
        free: format!("{} free", format::bytes(v.free)).into(),
        fraction: v.fraction(),
        network: v.kind == Kind::Network,
    }
}

/// New volumes from the sampling thread.
pub fn update(w: &MainWindow, volumes: &[Volume]) {
    let cards: Vec<VolumeInfo> = volumes.iter().map(card).collect();
    let status = match cards.len() {
        0 => "No volumes found.".to_string(),
        1 => "1 volume".to_string(),
        n => format!("{n} volumes"),
    };
    w.set_volumes(ModelRc::new(VecModel::from(cards)));
    w.set_storage_status(SharedString::from(status));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn sample() -> Vec<Volume> {
        vec![
            Volume {
                name: "Macintosh HD".into(),
                mount: "/".into(),
                file_system: "apfs".into(),
                kind: Kind::Startup,
                total: 4 << 40,
                free: 1 << 40,
                read_only: false,
            },
            Volume {
                name: "Backup".into(),
                mount: "/Volumes/Backup".into(),
                file_system: "smbfs".into(),
                kind: Kind::Network,
                total: 1 << 30,
                free: 1 << 30,
                read_only: true,
            },
        ]
    }

    #[test]
    fn a_card_shows_name_total_used_and_free() {
        let c = card(&sample()[0]);
        assert_eq!(c.name, "Macintosh HD");
        assert_eq!(c.total, "4.0 TB");
        assert_eq!(c.used, "3.0 TB used");
        assert_eq!(c.free, "1.0 TB free");
        assert_eq!(c.fraction, 0.75);
        assert_eq!(c.detail, "Startup disk · apfs");
        let n = card(&sample()[1]);
        assert_eq!(n.detail, "Network · smbfs · read-only");
        assert!(n.network);
        assert_eq!(n.fraction, 0.0);
    }
}
