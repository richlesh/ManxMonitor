//! The Storage page: every attached volume and mount point, with its size,
//! used and free space.
//!
//! * macOS: the mounts Finder shows (`getmntinfo` without
//!   `MNT_DONTBROWSE`), so the startup disk appears once and system,
//!   recovery and Time Machine volumes are left out.
//! * Linux: `/proc/self/mounts`, keeping real devices and network file
//!   systems and leaving out pseudo, snap and container mounts, with sizes
//!   from `statvfs`.
//! * Windows: the drives `sysinfo` lists.
//!
//! Used space is the total less what is free, the way Finder and Explorer
//! count it (on APFS the volumes of a container share their space).

/// Where a volume lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// The disk the system started from.
    Startup,
    Internal,
    Removable,
    Network,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Startup => "Startup disk",
            Kind::Internal => "Internal",
            Kind::Removable => "External",
            Kind::Network => "Network",
        }
    }
}

/// One volume.
#[derive(Debug, Clone, PartialEq)]
pub struct Volume {
    pub name: String,
    pub mount: String,
    pub file_system: String,
    pub kind: Kind,
    pub total: u64,
    pub free: u64,
    pub read_only: bool,
}

impl Volume {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    /// Used space, 0 to 1.
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.used() as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }
}

/// The volumes, startup disk first, then internal, external and network,
/// each alphabetically. Network mounts can be slow to answer, so call this
/// off the UI thread.
pub fn volumes() -> Vec<Volume> {
    let mut v = os::volumes();
    sort(&mut v);
    v
}

pub fn sort(v: &mut [Volume]) {
    v.sort_by(|a, b| {
        a.kind
            .cmp(&b.kind)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.mount.cmp(&b.mount))
    });
}

/// The last part of a mount point, as a name: `/Volumes/Backup` is
/// "Backup", `/` is `root_name`.
pub fn name_of_mount(mount: &str, root_name: &str) -> String {
    let trimmed = mount.trim_end_matches(['/', '\\']);
    match trimmed.rsplit(['/', '\\']).next() {
        Some(last) if !last.is_empty() => last.to_string(),
        _ => root_name.to_string(),
    }
}

/// Network file systems, on every OS's naming.
pub fn is_network_fs(fs: &str) -> bool {
    matches!(
        fs.to_ascii_lowercase().as_str(),
        "smbfs"
            | "nfs"
            | "nfs4"
            | "cifs"
            | "smb3"
            | "afpfs"
            | "webdav"
            | "fuse.sshfs"
            | "sshfs"
            | "9p"
            | "davfs"
            | "ftpfs"
    )
}

/// Linux: the mounts in `/proc/self/mounts` worth showing, as (device,
/// mount point, file system). Octal escapes (`\040` for a space) are decoded.
/// Each device appears once, at its shortest mount point (btrfs subvolumes
/// and bind mounts share one).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_mounts(text: &str) -> Vec<(String, String, String)> {
    fn unescape(s: &str) -> String {
        let b = s.as_bytes();
        let mut out = Vec::with_capacity(b.len());
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'\\'
                && i + 3 < b.len()
                && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
            {
                let n = (b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0');
                out.push(n);
                i += 4;
            } else {
                out.push(b[i]);
                i += 1;
            }
        }
        String::from_utf8_lossy(&out).into_owned()
    }
    let mut out: Vec<(String, String, String)> = Vec::new();
    for line in text.lines() {
        let mut f = line.split_whitespace();
        let (Some(dev), Some(mnt), Some(fs)) = (f.next(), f.next(), f.next()) else {
            continue;
        };
        let (dev, mnt) = (unescape(dev), unescape(mnt));
        let real = dev.starts_with("/dev/") && !dev.starts_with("/dev/loop");
        let skip_fs = matches!(
            fs,
            "squashfs" | "overlay" | "tmpfs" | "devtmpfs" | "iso9660" | "ramfs"
        );
        let skip_mount = [
            "/snap/",
            "/var/lib/docker/",
            "/var/snap/",
            "/run/",
            "/proc",
            "/sys",
        ]
        .iter()
        .any(|p| mnt.starts_with(p))
            || mnt == "/boot/efi"
            || mnt == "/efi";
        if !(real || is_network_fs(fs)) || skip_fs || skip_mount {
            continue;
        }
        match out.iter_mut().find(|(d, _, _)| *d == dev) {
            Some(e) if mnt.len() < e.1.len() => e.1 = mnt,
            Some(_) => {}
            None => out.push((dev, mnt, fs.to_string())),
        }
    }
    out
}

#[cfg(target_os = "macos")]
mod os {
    use super::*;
    use std::ffi::CStr;

    fn text(raw: &[libc::c_char]) -> String {
        // SAFETY: statfs strings are NUL-terminated within their arrays.
        unsafe { CStr::from_ptr(raw.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn volumes() -> Vec<Volume> {
        // The startup disk's name ("Macintosh HD") as sysinfo reads it.
        let disks = sysinfo::Disks::new_with_refreshed_list();
        let name_for = |mount: &str| {
            disks
                .list()
                .iter()
                .find(|d| d.mount_point().to_str() == Some(mount))
                .map(|d| d.name().to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
        };
        let removable = |mount: &str| {
            disks
                .list()
                .iter()
                .any(|d| d.mount_point().to_str() == Some(mount) && d.is_removable())
        };
        let mut mounts: *mut libc::statfs = std::ptr::null_mut();
        // SAFETY: getmntinfo points `mounts` at its own buffer of `n` entries.
        // MNT_NOWAIT uses the cached sizes, so a dead network share can't hang.
        let n = unsafe { libc::getmntinfo(&mut mounts, libc::MNT_NOWAIT) };
        if n <= 0 || mounts.is_null() {
            return Vec::new();
        }
        let list = unsafe { std::slice::from_raw_parts(mounts, n as usize) };
        list.iter()
            .filter(|m| m.f_flags & libc::MNT_DONTBROWSE as u32 == 0 && m.f_blocks > 0)
            .map(|m| {
                let mount = text(&m.f_mntonname);
                let fs = text(&m.f_fstypename);
                let block = m.f_bsize as u64;
                let kind = if m.f_flags & libc::MNT_ROOTFS as u32 != 0 {
                    Kind::Startup
                } else if is_network_fs(&fs) || m.f_flags & libc::MNT_LOCAL as u32 == 0 {
                    Kind::Network
                } else if removable(&mount) {
                    Kind::Removable
                } else {
                    Kind::Internal
                };
                Volume {
                    name: name_for(&mount).unwrap_or_else(|| name_of_mount(&mount, "Macintosh HD")),
                    file_system: fs,
                    kind,
                    total: m.f_blocks * block,
                    free: m.f_bavail * block,
                    read_only: m.f_flags & libc::MNT_RDONLY as u32 != 0,
                    mount,
                }
            })
            .collect()
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use std::ffi::CString;

    pub fn volumes() -> Vec<Volume> {
        let text = std::fs::read_to_string("/proc/self/mounts").unwrap_or_default();
        let labels = labels();
        parse_mounts(&text)
            .into_iter()
            .filter_map(|(dev, mount, fs)| {
                let c = CString::new(mount.clone()).ok()?;
                // SAFETY: statvfs fills the struct for a NUL-terminated path.
                let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
                if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 || s.f_blocks == 0 {
                    return None;
                }
                let block = s.f_frsize as u64;
                let removable = removable(&dev);
                let kind = if mount == "/" {
                    Kind::Startup
                } else if is_network_fs(&fs) {
                    Kind::Network
                } else if removable {
                    Kind::Removable
                } else {
                    Kind::Internal
                };
                let name = labels
                    .iter()
                    .find(|(d, _)| *d == dev)
                    .map(|(_, l)| l.clone())
                    .unwrap_or_else(|| name_of_mount(&mount, "System"));
                Some(Volume {
                    name,
                    file_system: fs,
                    kind,
                    total: s.f_blocks as u64 * block,
                    free: s.f_bavail as u64 * block,
                    read_only: s.f_flag & libc::ST_RDONLY != 0,
                    mount,
                })
            })
            .collect()
    }

    /// File system labels by device, from `/dev/disk/by-label`.
    fn labels() -> Vec<(String, String)> {
        std::fs::read_dir("/dev/disk/by-label")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let target = std::fs::canonicalize(e.path()).ok()?;
                let label = e.file_name().to_string_lossy().replace("\\x20", " ");
                Some((target.to_string_lossy().into_owned(), label))
            })
            .collect()
    }

    /// Whether the disk holding `/dev/sdb1` (or `nvme0n1p2`) is removable.
    fn removable(dev: &str) -> bool {
        let name = dev.trim_start_matches("/dev/");
        let disk = std::fs::read_dir("/sys/block")
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .find(|d| name.starts_with(d.as_str()));
        disk.and_then(|d| std::fs::read_to_string(format!("/sys/block/{d}/removable")).ok())
            .is_some_and(|r| r.trim() == "1")
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod os {
    use super::*;

    pub fn volumes() -> Vec<Volume> {
        let disks = sysinfo::Disks::new_with_refreshed_list();
        let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        disks
            .list()
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| {
                let mount = d.mount_point().to_string_lossy().into_owned();
                let label = d.name().to_string_lossy().into_owned();
                let letter = mount.trim_end_matches('\\').to_string();
                let fs = d.file_system().to_string_lossy().into_owned();
                let kind = if letter.eq_ignore_ascii_case(&system) {
                    Kind::Startup
                } else if is_network_fs(&fs) {
                    Kind::Network
                } else if d.is_removable() {
                    Kind::Removable
                } else {
                    Kind::Internal
                };
                Volume {
                    name: if label.is_empty() {
                        format!("Local Disk ({letter})")
                    } else {
                        format!("{label} ({letter})")
                    },
                    file_system: fs,
                    kind,
                    total: d.total_space(),
                    free: d.available_space(),
                    read_only: d.is_read_only(),
                    mount,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vol(name: &str, kind: Kind, total: u64, free: u64) -> Volume {
        Volume {
            name: name.into(),
            mount: format!("/Volumes/{name}"),
            file_system: "apfs".into(),
            kind,
            total,
            free,
            read_only: false,
        }
    }

    #[test]
    fn used_is_total_less_free_and_the_fraction_is_safe() {
        let v = vol("a", Kind::Internal, 1000, 250);
        assert_eq!((v.used(), v.fraction()), (750, 0.75));
        assert_eq!(vol("b", Kind::Internal, 0, 0).fraction(), 0.0);
        assert_eq!(
            vol("c", Kind::Internal, 10, 20).used(),
            0,
            "never below zero"
        );
    }

    #[test]
    fn volumes_sort_startup_first_then_by_kind_and_name() {
        let mut v = vec![
            vol("Users", Kind::Network, 1, 0),
            vol("zeta", Kind::Removable, 1, 0),
            vol("Macintosh HD", Kind::Startup, 1, 0),
            vol("alpha", Kind::Removable, 1, 0),
            vol("Data", Kind::Internal, 1, 0),
        ];
        sort(&mut v);
        let names: Vec<&str> = v.iter().map(|v| v.name.as_str()).collect();
        assert_eq!(names, ["Macintosh HD", "Data", "alpha", "zeta", "Users"]);
    }

    #[test]
    fn names_come_from_mount_points() {
        assert_eq!(
            name_of_mount("/Volumes/Orico-IG740-PRO", "x"),
            "Orico-IG740-PRO"
        );
        assert_eq!(name_of_mount("/", "Macintosh HD"), "Macintosh HD");
        assert_eq!(name_of_mount("/media/rich/USB STICK/", "x"), "USB STICK");
        assert_eq!(name_of_mount("D:\\", "x"), "D:");
        assert!(is_network_fs("smbfs") && is_network_fs("NFS4") && !is_network_fs("apfs"));
    }

    #[test]
    fn linux_mounts_are_filtered_and_decoded() {
        let mounts = "sysfs /sys sysfs rw 0 0\n\
            proc /proc proc rw 0 0\n\
            /dev/nvme0n1p2 / ext4 rw,relatime 0 0\n\
            /dev/nvme0n1p1 /boot/efi vfat rw 0 0\n\
            tmpfs /run tmpfs rw 0 0\n\
            /dev/loop3 /snap/core22/1380 squashfs ro 0 0\n\
            /dev/sda1 /home btrfs rw,subvol=/@home 0 0\n\
            /dev/sda1 /home/rich/.snapshots btrfs rw 0 0\n\
            /dev/sdb1 /media/rich/USB\\040STICK vfat rw 0 0\n\
            nas:/export /mnt/nas nfs4 rw 0 0\n\
            overlay /var/lib/docker/overlay2/x/merged overlay rw 0 0\n";
        let got: Vec<(String, String)> = parse_mounts(mounts)
            .into_iter()
            .map(|(_, m, fs)| (m, fs))
            .collect();
        assert_eq!(
            got,
            [
                ("/".to_string(), "ext4".to_string()),
                ("/home".to_string(), "btrfs".to_string()),
                ("/media/rich/USB STICK".to_string(), "vfat".to_string()),
                ("/mnt/nas".to_string(), "nfs4".to_string()),
            ]
        );
    }

    #[test]
    fn this_machine_has_a_startup_disk() {
        let v = volumes();
        let first = v.first().expect("at least one volume");
        assert_eq!(first.kind, Kind::Startup, "{v:?}");
        assert!(first.total > 0 && first.free <= first.total);
        assert_eq!(v.iter().filter(|v| v.kind == Kind::Startup).count(), 1);
    }
}
