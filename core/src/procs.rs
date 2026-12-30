//! The Processes page: every process, as a tree of applications and
//! background processes with their child processes under them, plus the
//! column model, the filter, and stopping a process.
//!
//! What counts as an application differs by OS:
//! * macOS: a "Foreground" app as Launch Services lists it (`lsappinfo`),
//!   the ones with a Dock icon.
//! * Windows: a process with a visible top-level window, as Task Manager
//!   counts them.
//! * Linux: a process of the user whose environment has a display
//!   (`DISPLAY` or `WAYLAND_DISPLAY`) and whose parent doesn't.
//!
//! An application is shown under "Applications" with its own children; it
//! is taken out of its parent's children there. Everything else is under
//! "Background Processes", in its parent–child tree.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use sysinfo::{ProcessStatus, System, Users};

/// One process.
#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    pub status: String,
    pub user: String,
    /// Share of the whole machine's CPU, 0 to 100.
    pub cpu: f32,
    /// Resident memory in bytes.
    pub memory: u64,
    /// `None` when the OS won't say (another user's process on macOS).
    pub threads: Option<u32>,
    /// CPU time used since it started, in milliseconds.
    pub cpu_time_ms: Option<u64>,
    pub is_app: bool,
}

/// A status in words.
pub fn status_name(s: ProcessStatus) -> &'static str {
    match s {
        ProcessStatus::Run => "Running",
        ProcessStatus::Sleep | ProcessStatus::Idle => "Sleeping",
        ProcessStatus::Stop => "Stopped",
        ProcessStatus::Zombie => "Zombie",
        ProcessStatus::Dead => "Exited",
        ProcessStatus::Tracing => "Traced",
        ProcessStatus::UninterruptibleDiskSleep => "Waiting",
        ProcessStatus::Parked | ProcessStatus::Wakekill | ProcessStatus::Waking => "Sleeping",
        ProcessStatus::LockBlocked => "Blocked",
        _ => "Unknown",
    }
}

/// Every process `system` knows, with the OS-specific details added.
/// Refresh every process in `system`: sysinfo's usual readings (memory,
/// CPU, disk, executable, tasks) plus the user, which
/// `System::refresh_processes` leaves out. The user is read once per process.
pub fn refresh(system: &mut System) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_disk_usage()
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_tasks()
            .with_user(UpdateKind::OnlyIfNotSet),
    );
}

/// `system` must have been refreshed with [`refresh`], `users` with users.
pub fn collect(system: &System, users: &Users) -> Vec<Proc> {
    let cpus = system.cpus().len().max(1) as f32;
    let extra = os::extras();
    let mut out: Vec<Proc> = system
        .processes()
        .iter()
        .map(|(pid, p)| {
            let pid = pid.as_u32();
            let bsd = extra.bsd.get(&pid).copied();
            let uid = p
                .user_id()
                .cloned()
                .or_else(|| bsd.and_then(|(_, uid, _)| uid_of(uid)));
            let user = uid
                .and_then(|u| users.get_user_by_id(&u))
                .map(|u| u.name().to_string())
                .unwrap_or_default();
            let parent = p.parent().map(|q| q.as_u32()).or(bsd.map(|(pp, _, _)| pp));
            let ms = p.accumulated_cpu_time();
            let threads = extra
                .threads
                .get(&pid)
                .copied()
                .or_else(|| p.tasks().map(|t| t.len() as u32).filter(|&n| n > 0));
            Proc {
                pid,
                // A process that is its own parent (pid 0) has none.
                parent: parent.filter(|&q| q != pid),
                name: p.name().to_string_lossy().into_owned(),
                status: match bsd {
                    Some((_, _, st)) => st.to_string(),
                    None => status_name(p.status()).to_string(),
                },
                user,
                cpu: (p.cpu_usage() / cpus).clamp(0.0, 100.0),
                memory: p.memory(),
                threads,
                // Zero means "not readable" (other users' processes on macOS).
                cpu_time_ms: (ms > 0).then_some(ms),
                is_app: extra.apps.contains(&pid),
            }
        })
        .collect();
    os::refine_apps(&mut out);
    out.sort_by_key(|p| p.pid);
    out
}

/// A numeric user ID as `sysinfo` has it (Unix only; Windows uses SIDs).
#[cfg(unix)]
fn uid_of(uid: u32) -> Option<sysinfo::Uid> {
    sysinfo::Uid::try_from(uid as usize).ok()
}

#[cfg(not(unix))]
fn uid_of(_: u32) -> Option<sysinfo::Uid> {
    None
}

/// What the OS tells beyond `sysinfo`.
#[derive(Default)]
struct Extras {
    threads: HashMap<u32, u32>,
    apps: HashSet<u32>,
    /// Parent, user ID and status for processes `sysinfo` can't read
    /// (other users' processes on macOS).
    bsd: HashMap<u32, (u32, u32, &'static str)>,
}

// ---------------------------------------------------------------------------
// Columns, sorting and filtering
// ---------------------------------------------------------------------------

/// The table's columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Name,
    Pid,
    Status,
    User,
    Cpu,
    Memory,
    Threads,
    CpuTime,
}

impl Column {
    pub const ALL: [Column; 8] = [
        Column::Name,
        Column::Pid,
        Column::Status,
        Column::User,
        Column::Cpu,
        Column::Memory,
        Column::Threads,
        Column::CpuTime,
    ];

    /// The name saved in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Column::Name => "name",
            Column::Pid => "pid",
            Column::Status => "status",
            Column::User => "user",
            Column::Cpu => "cpu",
            Column::Memory => "memory",
            Column::Threads => "threads",
            Column::CpuTime => "cpu_time",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }

    pub fn title(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Pid => "PID",
            Column::Status => "Status",
            Column::User => "User",
            Column::Cpu => "CPU",
            Column::Memory => "Memory",
            Column::Threads => "Threads",
            Column::CpuTime => "CPU Time",
        }
    }

    /// Numbers line up on the right.
    pub fn right_aligned(self) -> bool {
        matches!(
            self,
            Column::Pid | Column::Cpu | Column::Memory | Column::Threads | Column::CpuTime
        )
    }

    pub fn text(self, p: &Proc) -> String {
        match self {
            Column::Name => p.name.clone(),
            Column::Pid => p.pid.to_string(),
            Column::Status => p.status.clone(),
            Column::User => p.user.clone(),
            Column::Cpu => format!("{:.1}%", p.cpu),
            // macOS reports no memory for other users' processes.
            Column::Memory if p.memory == 0 => "—".into(),
            Column::Memory => crate::format::bytes(p.memory),
            Column::Threads => p
                .threads
                .map(|t| t.to_string())
                .unwrap_or_else(|| "—".into()),
            Column::CpuTime => p.cpu_time_ms.map(cpu_time).unwrap_or_else(|| "—".into()),
        }
    }

    /// Ascending order in this column; ties go by name, then PID.
    pub fn compare(self, a: &Proc, b: &Proc) -> Ordering {
        let text = |s: &str| s.to_lowercase();
        let by = match self {
            Column::Name => text(&a.name).cmp(&text(&b.name)),
            Column::Pid => a.pid.cmp(&b.pid),
            Column::Status => a.status.cmp(&b.status),
            Column::User => text(&a.user).cmp(&text(&b.user)),
            Column::Cpu => a.cpu.total_cmp(&b.cpu),
            Column::Memory => a.memory.cmp(&b.memory),
            Column::Threads => a.threads.cmp(&b.threads),
            Column::CpuTime => a.cpu_time_ms.cmp(&b.cpu_time_ms),
        };
        by.then_with(|| text(&a.name).cmp(&text(&b.name)))
            .then_with(|| a.pid.cmp(&b.pid))
    }
}

/// CPU time as `0:42`, `12:05`, `3:04:05` or `2d 3:04:05`.
pub fn cpu_time(ms: u64) -> String {
    let s = ms / 1000;
    let (d, h, m, s) = (s / 86_400, s / 3600 % 24, s / 60 % 60, s % 60);
    match (d, h) {
        (0, 0) => format!("{m}:{s:02}"),
        (0, h) => format!("{h}:{m:02}:{s:02}"),
        (d, h) => format!("{d}d {h}:{m:02}:{s:02}"),
    }
}

/// The saved column order: known ids in their order, then any missing column.
pub fn column_order(saved: &[String]) -> Vec<Column> {
    let mut out: Vec<Column> = Vec::new();
    for c in saved.iter().filter_map(|id| Column::from_id(id)) {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    for c in Column::ALL {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// What a filter term looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Name,
    Pid,
    Status,
    User,
    /// No key: the name, user or PID.
    Any,
}

/// A parsed filter: every term must match.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    pub terms: Vec<(Key, String)>,
}

impl Filter {
    /// `status: running name: xyz` or `pid:123` or just `safari`. Keys are
    /// name, pid, status and user (case-blind); a value runs to the next
    /// key. Words before the first key match the name, user or PID.
    pub fn parse(text: &str) -> Self {
        let key_of = |w: &str| -> Option<(Key, String)> {
            let (k, rest) = w.split_once(':')?;
            let key = match k.to_ascii_lowercase().as_str() {
                "name" => Key::Name,
                "pid" => Key::Pid,
                "status" => Key::Status,
                "user" => Key::User,
                _ => return None,
            };
            Some((key, rest.to_string()))
        };
        let mut terms: Vec<(Key, String)> = Vec::new();
        let mut current: Option<(Key, Vec<String>)> = None;
        let mut loose: Vec<String> = Vec::new();
        for w in text.split_whitespace() {
            if let Some((key, rest)) = key_of(w) {
                if let Some((k, v)) = current.take() {
                    terms.push((k, v.join(" ")));
                }
                let first = if rest.is_empty() { vec![] } else { vec![rest] };
                current = Some((key, first));
            } else if let Some((_, v)) = current.as_mut() {
                v.push(w.to_string());
            } else {
                loose.push(w.to_string());
            }
        }
        if let Some((k, v)) = current {
            terms.push((k, v.join(" ")));
        }
        if !loose.is_empty() {
            terms.insert(0, (Key::Any, loose.join(" ")));
        }
        terms.retain(|(_, v)| !v.trim().is_empty());
        for (_, v) in &mut terms {
            *v = v.trim().trim_matches('"').to_lowercase();
        }
        Self { terms }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn matches(&self, p: &Proc) -> bool {
        self.terms.iter().all(|(k, v)| {
            let name = p.name.to_lowercase();
            let user = p.user.to_lowercase();
            match k {
                Key::Name => name.contains(v.as_str()),
                Key::User => user.contains(v.as_str()),
                Key::Status => p.status.to_lowercase().starts_with(v.as_str()),
                Key::Pid => v
                    .split([',', ' '])
                    .filter(|x| !x.is_empty())
                    .any(|x| x.parse::<u32>().ok() == Some(p.pid)),
                Key::Any => {
                    name.contains(v.as_str())
                        || user.contains(v.as_str())
                        || p.pid.to_string() == *v
                }
            }
        })
    }
}

// ---------------------------------------------------------------------------
// The tree
// ---------------------------------------------------------------------------

/// The two groups at the top of the tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Applications,
    Background,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Applications => "Applications",
            Group::Background => "Background Processes",
        }
    }
}

/// One visible row.
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    /// A group heading, with how many top-level processes it has (or, with
    /// a filter, how many processes in it are shown).
    Group {
        group: Group,
        count: usize,
        open: bool,
    },
    /// A process: its index in the list given to [`Tree::rows`].
    Proc {
        index: usize,
        depth: usize,
        has_children: bool,
        open: bool,
    },
}

/// Which groups and processes are open.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    /// Processes whose children are shown.
    pub open: HashSet<u32>,
    /// Groups that are closed (both start open).
    pub closed_groups: HashSet<Group>,
}

impl Tree {
    /// The rows to show. Siblings are sorted by `sort`. With a filter, only
    /// matching processes and the processes above them are shown, with
    /// every group and process open.
    pub fn rows(&self, procs: &[Proc], sort: (Column, bool), filter: &Filter) -> Vec<Row> {
        let index: HashMap<u32, usize> =
            procs.iter().enumerate().map(|(i, p)| (p.pid, i)).collect();
        // An app is a top-level application unless an app is above it.
        let is_top_app = |i: usize| -> bool {
            if !procs[i].is_app {
                return false;
            }
            let mut seen = HashSet::new();
            let mut up = procs[i].parent;
            while let Some(pp) = up {
                if !seen.insert(pp) {
                    break;
                }
                match index.get(&pp) {
                    Some(&j) if procs[j].is_app => return false,
                    Some(&j) => up = procs[j].parent,
                    None => break,
                }
            }
            true
        };
        let top_app: Vec<bool> = (0..procs.len()).map(is_top_app).collect();
        let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut roots: Vec<usize> = Vec::new();
        for (i, p) in procs.iter().enumerate() {
            let parent = p.parent.and_then(|pp| index.get(&pp).copied());
            match parent {
                // A top-level app leaves its parent and goes under Applications.
                Some(j) if !top_app[i] => children.entry(j).or_default().push(i),
                _ if top_app[i] => {}
                _ => roots.push(i),
            }
        }
        let apps: Vec<usize> = (0..procs.len()).filter(|&i| top_app[i]).collect();

        // With a filter: which processes match, or have a match below them.
        let filtering = !filter.is_empty();
        let mut keep = vec![!filtering; procs.len()];
        if filtering {
            fn mark(
                i: usize,
                procs: &[Proc],
                children: &HashMap<usize, Vec<usize>>,
                filter: &Filter,
                keep: &mut [bool],
                depth: usize,
            ) -> bool {
                let mut any = filter.matches(&procs[i]);
                if depth < 64 {
                    for &c in children.get(&i).map(Vec::as_slice).unwrap_or(&[]) {
                        any |= mark(c, procs, children, filter, keep, depth + 1);
                    }
                }
                keep[i] = any;
                any
            }
            for &r in apps.iter().chain(&roots) {
                mark(r, procs, &children, filter, &mut keep, 0);
            }
        }

        let (col, desc) = sort;
        let sorted = |list: &[usize]| -> Vec<usize> {
            let mut v: Vec<usize> = list.iter().copied().filter(|&i| keep[i]).collect();
            v.sort_by(|&a, &b| {
                let o = col.compare(&procs[a], &procs[b]);
                if desc {
                    o.reverse()
                } else {
                    o
                }
            });
            v
        };
        let count = |list: &[usize]| -> usize {
            fn n(i: usize, ch: &HashMap<usize, Vec<usize>>, keep: &[bool], d: usize) -> usize {
                if !keep[i] {
                    return 0;
                }
                1 + if d < 64 {
                    ch.get(&i)
                        .map(|c| c.iter().map(|&c| n(c, ch, keep, d + 1)).sum())
                        .unwrap_or(0)
                } else {
                    0
                }
            }
            list.iter().map(|&i| n(i, &children, &keep, 0)).sum()
        };

        let mut rows = Vec::new();
        for (group, list) in [(Group::Applications, &apps), (Group::Background, &roots)] {
            let open = filtering || !self.closed_groups.contains(&group);
            let shown = if filtering { count(list) } else { list.len() };
            if filtering && shown == 0 {
                continue;
            }
            rows.push(Row::Group {
                group,
                count: shown,
                open,
            });
            if !open {
                continue;
            }
            let mut stack: Vec<(usize, usize)> =
                sorted(list).into_iter().rev().map(|i| (i, 0)).collect();
            while let Some((i, depth)) = stack.pop() {
                let kids = sorted(children.get(&i).map(Vec::as_slice).unwrap_or(&[]));
                let is_open = filtering || self.open.contains(&procs[i].pid);
                rows.push(Row::Proc {
                    index: i,
                    depth,
                    has_children: !kids.is_empty(),
                    open: is_open,
                });
                if is_open && depth < 64 {
                    stack.extend(kids.into_iter().rev().map(|c| (c, depth + 1)));
                }
            }
        }
        rows
    }

    /// Open or close a process's children.
    pub fn toggle(&mut self, pid: u32) {
        if !self.open.remove(&pid) {
            self.open.insert(pid);
        }
    }

    pub fn toggle_group(&mut self, g: Group) {
        if !self.closed_groups.remove(&g) {
            self.closed_groups.insert(g);
        }
    }
}

// ---------------------------------------------------------------------------
// Stopping a process
// ---------------------------------------------------------------------------

/// Why a process can't be stopped from here.
pub fn protected(pid: u32) -> Option<&'static str> {
    if pid == std::process::id() {
        Some("ManxMonitor itself")
    } else if pid <= 1 {
        Some("a core part of the operating system")
    } else {
        None
    }
}

/// Ask a process to quit (SIGTERM on Linux and macOS; on Windows it is
/// ended, as Task Manager's End task does).
pub fn stop(pid: u32) -> Result<(), String> {
    if let Some(why) = protected(pid) {
        return Err(format!("{pid} is {why}"));
    }
    os::stop(pid)
}

// ---------------------------------------------------------------------------
// The OS-specific parts
// ---------------------------------------------------------------------------

/// `lsappinfo list` on macOS: the pids of the "Foreground" applications.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn parse_lsappinfo(text: &str) -> HashSet<u32> {
    text.lines()
        .filter(|l| l.contains("type=\"Foreground\""))
        .filter_map(|l| {
            let rest = l.trim_start().strip_prefix("pid = ")?;
            rest.split_whitespace().next()?.parse().ok()
        })
        .collect()
}

/// macOS `p_stat`: 1 starting, 2 alive (running or waiting), 4 stopped,
/// 5 zombie.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn bsd_status(p_stat: u32) -> &'static str {
    match p_stat {
        1 => "Starting",
        2 => "Running",
        3 => "Sleeping",
        4 => "Stopped",
        5 => "Zombie",
        _ => "Unknown",
    }
}

/// Linux: whether `/proc/<pid>/environ` names a display.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn environ_has_display(environ: &[u8]) -> bool {
    environ.split(|&b| b == 0).any(|v| {
        (v.starts_with(b"DISPLAY=") || v.starts_with(b"WAYLAND_DISPLAY=")) && !v.ends_with(b"=")
    })
}

/// Linux: the thread count, field 20 of `/proc/<pid>/stat` (after the
/// command name, which may hold spaces and parentheses).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn stat_threads(stat: &str) -> Option<u32> {
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(17)?.parse().ok()
}

#[cfg(unix)]
fn unix_stop(pid: u32) -> Result<(), String> {
    // SAFETY: kill(2) with a positive pid only signals that one process.
    let r = unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    if r == 0 {
        return Ok(());
    }
    Err(match std::io::Error::last_os_error().raw_os_error() {
        Some(libc::EPERM) => format!("Not allowed to stop {pid}: it belongs to another user"),
        Some(libc::ESRCH) => format!("{pid} has already exited"),
        _ => format!("Couldn't stop {pid}: {}", std::io::Error::last_os_error()),
    })
}

#[cfg(target_os = "macos")]
mod os {
    use super::*;

    pub fn extras() -> Extras {
        let mut e = Extras::default();
        if let Ok(text) = crate::info::run("/usr/bin/lsappinfo", &["list"]) {
            e.apps = parse_lsappinfo(&text);
        }
        e.threads = threads();
        e.bsd = bsd();
        e
    }

    /// Every process's parent, user and state, which macOS tells anyone
    /// (as `ps` shows them).
    fn bsd() -> HashMap<u32, (u32, u32, &'static str)> {
        let mut out = HashMap::new();
        for pid in all_pids() {
            // SAFETY: plain data, and the size passed is its size.
            let mut b: libc::proc_bsdshortinfo = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<libc::proc_bsdshortinfo>() as libc::c_int;
            let r = unsafe {
                libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDT_SHORTBSDINFO,
                    0,
                    &mut b as *mut _ as *mut libc::c_void,
                    size,
                )
            };
            if r == size {
                out.insert(
                    pid as u32,
                    (b.pbsi_ppid, b.pbsi_uid, bsd_status(b.pbsi_status)),
                );
            }
        }
        out
    }

    fn all_pids() -> Vec<libc::pid_t> {
        let mut pids = vec![0 as libc::pid_t; 8192];
        // SAFETY: the buffer is as long as the size given.
        let bytes = unsafe {
            libc::proc_listallpids(
                pids.as_mut_ptr() as *mut libc::c_void,
                (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int,
            )
        };
        pids.truncate((bytes.max(0) as usize).min(pids.len()));
        pids.retain(|&p| p > 0);
        pids
    }

    /// Thread counts of the processes we may look at (our own user's).
    fn threads() -> HashMap<u32, u32> {
        let mut out = HashMap::new();
        for pid in all_pids() {
            // SAFETY: proc_taskinfo is plain data; the size passed is its size.
            let mut info: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
            let r = unsafe {
                libc::proc_pidinfo(
                    pid,
                    libc::PROC_PIDTASKINFO,
                    0,
                    &mut info as *mut _ as *mut libc::c_void,
                    size,
                )
            };
            if r == size && info.pti_threadnum > 0 {
                out.insert(pid as u32, info.pti_threadnum as u32);
            }
        }
        out
    }

    pub fn refine_apps(_: &mut [Proc]) {}

    pub fn stop(pid: u32) -> Result<(), String> {
        unix_stop(pid)
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use std::fs;

    pub fn extras() -> Extras {
        let mut e = Extras::default();
        for entry in fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            if let Some(n) = fs::read_to_string(entry.path().join("stat"))
                .ok()
                .as_deref()
                .and_then(stat_threads)
            {
                e.threads.insert(pid, n);
            }
            // Only the user's own environments can be read.
            if let Ok(env) = fs::read(entry.path().join("environ")) {
                if environ_has_display(&env) {
                    e.apps.insert(pid);
                }
            }
        }
        e
    }

    /// A process with a display whose parent has one too is part of that
    /// app (or of the desktop session), not an app of its own; and the
    /// session's own processes (started by systemd or the display manager)
    /// count as background.
    pub fn refine_apps(procs: &mut [Proc]) {
        let with_display: HashSet<u32> = procs.iter().filter(|p| p.is_app).map(|p| p.pid).collect();
        let session = |n: &str| {
            matches!(
                n,
                "gnome-shell"
                    | "kwin_wayland"
                    | "kwin_x11"
                    | "plasmashell"
                    | "Xwayland"
                    | "Xorg"
                    | "systemd"
                    | "dbus-daemon"
                    | "gnome-session-binary"
                    | "xdg-desktop-portal"
            ) || n.starts_with("gsd-")
                || n.starts_with("xdg-")
                || n.starts_with("at-spi")
                || n.starts_with("pipewire")
                || n.starts_with("wireplumber")
                || n.ends_with("-daemon")
        };
        let session_pids: HashSet<u32> = procs
            .iter()
            .filter(|p| session(&p.name))
            .map(|p| p.pid)
            .collect();
        for p in procs.iter_mut() {
            let parent_has = p
                .parent
                .is_some_and(|pp| with_display.contains(&pp) && !session_pids.contains(&pp));
            if p.is_app && (parent_has || session(&p.name)) {
                p.is_app = false;
            }
        }
    }

    pub fn stop(pid: u32) -> Result<(), String> {
        unix_stop(pid)
    }
}

#[cfg(target_os = "windows")]
mod os {
    use super::*;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };

    pub fn extras() -> Extras {
        let mut e = Extras::default();
        unsafe {
            if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
                let mut entry = PROCESSENTRY32W {
                    dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                    ..Default::default()
                };
                let mut ok = Process32FirstW(snap, &mut entry).is_ok();
                while ok {
                    e.threads.insert(entry.th32ProcessID, entry.cntThreads);
                    ok = Process32NextW(snap, &mut entry).is_ok();
                }
                let _ = CloseHandle(snap);
            }
            let _ = EnumWindows(Some(window), LPARAM(&mut e.apps as *mut _ as isize));
        }
        e
    }

    /// A visible window with no owner marks its process as an app.
    unsafe extern "system" fn window(hwnd: HWND, data: LPARAM) -> BOOL {
        let apps = &mut *(data.0 as *mut HashSet<u32>);
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        if IsWindowVisible(hwnd).as_bool() && !owned {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != 0 {
                apps.insert(pid);
            }
        }
        BOOL(1)
    }

    pub fn refine_apps(procs: &mut [Proc]) {
        // The desktop shell has windows but is part of Windows.
        for p in procs.iter_mut() {
            if p.name.eq_ignore_ascii_case("explorer.exe") && p.user.is_empty() {
                p.is_app = false;
            }
        }
    }

    pub fn stop(pid: u32) -> Result<(), String> {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, false, pid)
                .map_err(|_| format!("Not allowed to stop {pid}"))?;
            let r = TerminateProcess(h, 1);
            let _ = CloseHandle(h);
            r.map_err(|e| format!("Couldn't stop {pid}: {e}"))
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod os {
    use super::*;
    pub fn extras() -> Extras {
        Extras::default()
    }
    pub fn refine_apps(_: &mut [Proc]) {}
    pub fn stop(pid: u32) -> Result<(), String> {
        Err(format!("Stopping {pid} isn't supported here"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: Option<u32>, name: &str, app: bool) -> Proc {
        Proc {
            pid,
            parent,
            name: name.into(),
            status: "Running".into(),
            user: if pid < 100 {
                "root".into()
            } else {
                "rich".into()
            },
            cpu: pid as f32 / 100.0,
            memory: 100_000u64.saturating_sub(pid as u64),
            threads: Some(pid % 7),
            cpu_time_ms: Some(pid as u64 * 1000),
            is_app: app,
        }
    }

    /// launchd(1) > idea(500, app) > java(501) > helper(502); launchd >
    /// Finder(400, app); launchd > cron(10); kernel_task(0); a helper app
    /// (503) under idea isn't a top-level app.
    fn sample() -> Vec<Proc> {
        vec![
            p(0, None, "kernel_task", false),
            p(1, Some(0), "launchd", false),
            p(10, Some(1), "cron", false),
            p(400, Some(1), "Finder", true),
            p(500, Some(1), "idea", true),
            p(501, Some(500), "java", false),
            p(502, Some(501), "helper", false),
            p(503, Some(500), "Helper App", true),
        ]
    }

    fn labels(rows: &[Row], procs: &[Proc]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Group { group, count, .. } => format!("[{} {count}]", group.title()),
                Row::Proc { index, depth, .. } => {
                    format!("{}{}", "  ".repeat(*depth), procs[*index].name)
                }
            })
            .collect()
    }

    #[test]
    fn apps_come_first_with_their_children_and_the_rest_is_a_tree() {
        let procs = sample();
        let mut t = Tree::default();
        let by_name = (Column::Name, false);
        assert_eq!(
            labels(&t.rows(&procs, by_name, &Filter::default()), &procs),
            [
                "[Applications 2]",
                "Finder",
                "idea",
                "[Background Processes 1]",
                "kernel_task",
            ],
            "closed at first; idea's helper app stays inside idea"
        );
        t.toggle(500);
        t.toggle(501);
        t.toggle(0);
        t.toggle(1);
        assert_eq!(
            labels(&t.rows(&procs, by_name, &Filter::default()), &procs),
            [
                "[Applications 2]",
                "Finder",
                "idea",
                "  Helper App",
                "  java",
                "    helper",
                "[Background Processes 1]",
                "kernel_task",
                "  launchd",
                "    cron",
            ],
            "launchd keeps cron but not the apps"
        );
        let rows = t.rows(&procs, (Column::Pid, true), &Filter::default());
        assert_eq!(
            labels(&rows, &procs)[1..3],
            ["idea", "  Helper App"],
            "PID descending"
        );
        t.toggle_group(Group::Applications);
        let rows = t.rows(&procs, by_name, &Filter::default());
        assert_eq!(
            rows[0],
            Row::Group {
                group: Group::Applications,
                count: 2,
                open: false
            }
        );
        assert_eq!(labels(&rows, &procs)[1], "[Background Processes 1]");
    }

    #[test]
    fn a_filter_shows_matches_and_what_is_above_them() {
        let procs = sample();
        let t = Tree::default();
        let rows = t.rows(&procs, (Column::Name, false), &Filter::parse("name: help"));
        assert_eq!(
            labels(&rows, &procs),
            [
                "[Applications 4]",
                "idea",
                "  Helper App",
                "  java",
                "    helper"
            ],
            "opened; groups with no match are left out"
        );
        let rows = t.rows(&procs, (Column::Name, false), &Filter::parse("pid:10"));
        assert_eq!(
            labels(&rows, &procs),
            [
                "[Background Processes 3]",
                "kernel_task",
                "  launchd",
                "    cron"
            ]
        );
        assert!(t
            .rows(
                &procs,
                (Column::Name, false),
                &Filter::parse("name:nothing")
            )
            .is_empty());
    }

    #[test]
    fn filters_parse_keys_values_and_loose_words() {
        let f = Filter::parse("Status: running  Name: Visual Studio pid:12,13");
        assert_eq!(
            f.terms,
            [
                (Key::Status, "running".into()),
                (Key::Name, "visual studio".into()),
                (Key::Pid, "12,13".into()),
            ]
        );
        assert_eq!(
            Filter::parse("safari user:root").terms[0],
            (Key::Any, "safari".into())
        );
        assert_eq!(
            Filter::parse("url:x").terms,
            [(Key::Any, "url:x".into())],
            "unknown key"
        );
        assert!(Filter::parse("  name:  ").is_empty());
        let mut x = p(12344, None, "Safari", false);
        assert!(Filter::parse("PID: 12344").matches(&x));
        assert!(Filter::parse("status: run").matches(&x));
        assert!(!Filter::parse("status: sleeping").matches(&x));
        assert!(Filter::parse("saf").matches(&x) && Filter::parse("rich").matches(&x));
        assert!(Filter::parse("12344").matches(&x) && !Filter::parse("1234").matches(&x));
        x.status = "Sleeping".into();
        assert!(
            !Filter::parse("name:safari status:running").matches(&x),
            "all must match"
        );
    }

    #[test]
    fn columns_format_compare_and_keep_their_saved_order() {
        let a = p(500, None, "idea", true);
        assert_eq!(Column::CpuTime.text(&a), "8:20");
        assert_eq!(cpu_time(3_725_000), "1:02:05");
        assert_eq!(cpu_time(90_061_000), "1d 1:01:01");
        assert_eq!(Column::Cpu.text(&a), "5.0%");
        let mut none = a.clone();
        none.threads = None;
        assert_eq!(Column::Threads.text(&none), "—");
        none.memory = 0;
        assert_eq!(Column::Memory.text(&none), "—");
        assert_eq!(
            Column::Memory.compare(&p(1, None, "a", false), &p(2, None, "b", false)),
            Ordering::Greater
        );
        let order = column_order(&["cpu".into(), "bogus".into(), "name".into()]);
        assert_eq!(&order[..2], &[Column::Cpu, Column::Name]);
        assert_eq!(order.len(), 8);
        assert!(Column::Pid.right_aligned() && !Column::Name.right_aligned());
    }

    #[test]
    fn os_tool_output_parses() {
        let ls =
            " 9) \"Finder\" ASN:0x0-0x7cc3cbc:\n    pid = 52851 type=\"Foreground\" flavor=3\n\
                  10) \"Dock\" ASN:0x0-0x10010:\n    pid = 900 token=[] type=\"UIElement\"\n";
        assert_eq!(parse_lsappinfo(ls), HashSet::from([52851]));
        assert!(environ_has_display(b"HOME=/home/a\0DISPLAY=:0\0"));
        assert!(environ_has_display(b"WAYLAND_DISPLAY=wayland-0\0"));
        assert!(!environ_has_display(b"HOME=/home/a\0DISPLAY=\0"));
        let stat =
            "1234 (Web Content (x)) S 1 1234 1234 0 -1 4194560 1 0 0 0 5 6 0 0 20 0 37 0 100";
        assert_eq!(stat_threads(stat), Some(37));
        assert_eq!((bsd_status(2), bsd_status(5)), ("Running", "Zombie"));
        assert_eq!(protected(std::process::id()), Some("ManxMonitor itself"));
        assert!(protected(1).is_some() && protected(4242).is_none());
        assert!(stop(1).is_err(), "never sent");
    }

    #[test]
    fn this_machine_lists_its_processes() {
        let mut s = System::new();
        refresh(&mut s);
        let users = Users::new_with_refreshed_list();
        let procs = collect(&s, &users);
        let me = procs
            .iter()
            .find(|p| p.pid == std::process::id())
            .expect("this test");
        assert!(me.threads.unwrap_or(1) >= 1);
        // From sysinfo itself, not only macOS's proc_pidinfo fallback, so
        // Linux and Windows have users too.
        let own = s.process(sysinfo::Pid::from_u32(me.pid)).expect("listed");
        assert!(own.user_id().is_some(), "refresh reads the user");
        assert!(!me.user.is_empty(), "user names come from the user list");
        let rows = Tree::default().rows(&procs, (Column::Name, false), &Filter::default());
        assert!(matches!(rows.first(), Some(Row::Group { .. })));
    }
}
