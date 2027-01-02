//! One look at what the machine is doing, read with `sysinfo`.

use std::time::{Duration, Instant};

use crate::accel::Reading;
use sysinfo::{Components, Disks, Networks, System};

/// One process in the busiest-processes list.
#[derive(Debug, Clone, PartialEq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// Share of the whole machine's CPU, 0 to 100 (a process using one of
    /// eight cores fully shows as 12.5).
    pub cpu_percent: f32,
    /// Resident memory in bytes.
    pub memory: u64,
}

/// Everything shown on the Summary page, at one moment.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    /// Total CPU use, 0 to 100.
    pub cpu_percent: f32,
    pub cpu_count: usize,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_available: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    /// The hottest sensor, when the OS exposes any.
    pub temperature_c: Option<f32>,
    /// GPU use, 0 to 100 (macOS only for now).
    pub gpu_percent: Option<f32>,
    /// Whole-system power draw in watts (macOS; Linux and Windows on battery;
    /// Windows with an ACPI power meter).
    pub power_watts: Option<f32>,
    /// Each logical CPU's use, 0 to 100.
    pub cpu_cores: Vec<f32>,
    /// Whole-GPU use, 0 to 100, where the OS reports it apart from the
    /// engines (macOS: it includes compute work no engine shows). `None`
    /// elsewhere, where the GPU meter is the Renderer engine.
    pub gpu_total: Option<f32>,
    /// The GPU engines, in [`crate::accel::GPU_ENGINES`] order.
    pub gpu_engines: Vec<Reading>,
    /// Why the GPU graphs read "n/a" and how to fix it, when that is known
    /// (Linux: a Mali GPU with profiling off).
    pub gpu_note: Option<String>,
    /// One reading per NPU (Neural Engine); empty when there is none.
    pub npus: Vec<Reading>,
    pub net_rx_per_sec: u64,
    pub net_tx_per_sec: u64,
    /// The disk holding the root folder (`/` or the system drive).
    pub disk_total: u64,
    pub disk_used: u64,
    /// The busiest processes, most CPU first.
    pub processes: Vec<ProcessInfo>,
    pub process_count: usize,
    pub uptime_secs: u64,
    /// Every process, for the Processes page; only filled in when asked
    /// for with [`Sampler::set_all_processes`].
    pub all_processes: Option<Vec<crate::procs::Proc>>,
    /// Every volume, for the Storage page; only filled in when asked for
    /// with [`Sampler::set_volumes`].
    pub volumes: Option<Vec<crate::storage::Volume>>,
}

impl Snapshot {
    /// Memory in use as a fraction of the total, 0 to 1.
    pub fn mem_fraction(&self) -> f32 {
        fraction(self.mem_used, self.mem_total)
    }

    /// Swap in use as a fraction of the total, 0 to 1 (0 when there is none).
    pub fn swap_fraction(&self) -> f32 {
        fraction(self.swap_used, self.swap_total)
    }

    /// Disk space in use as a fraction of the total, 0 to 1.
    pub fn disk_fraction(&self) -> f32 {
        fraction(self.disk_used, self.disk_total)
    }
}

fn fraction(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64).clamp(0.0, 1.0) as f32
    }
}

/// The busiest `n` processes, most CPU first (ties: most memory first).
pub fn top_by_cpu(mut all: Vec<ProcessInfo>, n: usize) -> Vec<ProcessInfo> {
    all.sort_by(|a, b| {
        b.cpu_percent
            .total_cmp(&a.cpu_percent)
            .then(b.memory.cmp(&a.memory))
            .then(a.pid.cmp(&b.pid))
    });
    all.truncate(n);
    all
}

/// The hottest plausible reading among the sensors. Readings outside 1 to
/// 150 °C are sensor noise (some report 0 when unplugged).
pub fn hottest(readings: impl IntoIterator<Item = f32>) -> Option<f32> {
    readings
        .into_iter()
        .filter(|t| t.is_finite() && *t > 1.0 && *t < 150.0)
        .max_by(|a, b| a.total_cmp(b))
}

/// Reads the machine. Keep one and call [`sample`](Self::sample) at a steady
/// pace: CPU use and network rates are measured since the previous call.
pub struct Sampler {
    system: System,
    networks: Networks,
    components: Components,
    disks: Disks,
    top_n: usize,
    #[cfg(target_os = "macos")]
    power: crate::macos::Power,
    #[cfg(target_os = "windows")]
    sensors: crate::windows::Sensors,
    accel: crate::accel::Accel,
    last: Instant,
    samples: u64,
    all_processes: bool,
    volumes: bool,
    /// User names, read again now and then (accounts rarely change).
    users: Option<sysinfo::Users>,
}

impl Sampler {
    /// A sampler that reports the busiest `top_n` processes.
    pub fn new(top_n: usize) -> Self {
        let mut system = System::new();
        system.refresh_cpu_all();
        system.refresh_memory();
        crate::procs::refresh(&mut system);
        Self {
            system,
            networks: Networks::new_with_refreshed_list(),
            components: Components::new_with_refreshed_list(),
            disks: Disks::new_with_refreshed_list(),
            top_n,
            #[cfg(target_os = "macos")]
            power: Default::default(),
            #[cfg(target_os = "windows")]
            sensors: Default::default(),
            accel: Default::default(),
            last: Instant::now(),
            samples: 0,
            all_processes: false,
            volumes: false,
            users: None,
        }
    }

    /// Change how many processes [`sample`](Self::sample) reports.
    pub fn set_top_n(&mut self, top_n: usize) {
        self.top_n = top_n;
    }

    /// Whether [`sample`](Self::sample) lists every process too (it costs
    /// a few tens of milliseconds a sample).
    pub fn set_all_processes(&mut self, on: bool) {
        self.all_processes = on;
    }

    /// Whether [`sample`](Self::sample) lists every volume too.
    pub fn set_volumes(&mut self, on: bool) {
        self.volumes = on;
    }

    /// Read everything now. The first call after [`new`](Self::new) should
    /// come at least `sysinfo::MINIMUM_CPU_UPDATE_INTERVAL` later, or CPU use
    /// reads as 0.
    pub fn sample(&mut self) -> Snapshot {
        let elapsed = self.last.elapsed().max(Duration::from_millis(1));
        self.last = Instant::now();
        self.samples += 1;

        self.system.refresh_cpu_all();
        self.system.refresh_memory();
        crate::procs::refresh(&mut self.system);
        self.networks.refresh(true);
        self.components.refresh(true);
        // Disk space changes slowly and listing disks is the costliest part.
        if self.samples % 10 == 1 {
            self.disks = Disks::new_with_refreshed_list();
        }

        let cpu_count = self.system.cpus().len().max(1);
        let (rx, tx) = self
            .networks
            .list()
            .values()
            .fold((0u64, 0u64), |(r, t), n| {
                (r + n.received(), t + n.transmitted())
            });
        let per_sec = |bytes: u64| (bytes as f64 / elapsed.as_secs_f64()) as u64;

        let all: Vec<ProcessInfo> = self
            .system
            .processes()
            .iter()
            .map(|(pid, p)| ProcessInfo {
                pid: pid.as_u32(),
                name: p.name().to_string_lossy().into_owned(),
                cpu_percent: (p.cpu_usage() / cpu_count as f32).clamp(0.0, 100.0),
                memory: p.memory(),
            })
            .collect();
        let process_count = all.len();

        let root = self
            .disks
            .list()
            .iter()
            .find(|d| d.mount_point() == std::path::Path::new("/"))
            .or_else(|| self.disks.list().iter().max_by_key(|d| d.total_space()));
        let (disk_total, disk_used) = root
            .map(|d| {
                (
                    d.total_space(),
                    d.total_space().saturating_sub(d.available_space()),
                )
            })
            .unwrap_or((0, 0));

        let (engines, npus) = self.accel.read();
        #[cfg(target_os = "macos")]
        let (gpu_percent, power_watts) = (engines.device, self.power.watts());
        // Elsewhere the Summary page's GPU meter shows the renderer (3D) engine.
        #[cfg(not(target_os = "macos"))]
        let gpu_percent = engines.renderer.as_ref().map(crate::accel::Engine::value);
        #[cfg(target_os = "linux")]
        let power_watts = crate::linux::power_watts();
        #[cfg(target_os = "windows")]
        let power_watts = self.sensors.power_watts();
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        let power_watts = None;
        let temperature_c = hottest(
            self.components
                .list()
                .iter()
                .filter_map(|c| c.temperature()),
        );
        // Windows: sysinfo's temperatures need admin; the thermal zones don't.
        #[cfg(target_os = "windows")]
        let temperature_c = temperature_c.or_else(|| self.sensors.temperature_c());

        Snapshot {
            cpu_percent: self.system.global_cpu_usage().clamp(0.0, 100.0),
            cpu_count,
            mem_total: self.system.total_memory(),
            mem_used: self.system.used_memory(),
            mem_available: self.system.available_memory(),
            swap_total: self.system.total_swap(),
            swap_used: self.system.used_swap(),
            temperature_c,
            gpu_percent,
            power_watts,
            cpu_cores: self
                .system
                .cpus()
                .iter()
                .map(|c| c.cpu_usage().clamp(0.0, 100.0))
                .collect(),
            gpu_total: engines.device,
            gpu_engines: engines.readings(crate::accel::UNITS),
            npus,
            net_rx_per_sec: per_sec(rx),
            net_tx_per_sec: per_sec(tx),
            disk_total,
            disk_used,
            processes: top_by_cpu(all, self.top_n),
            process_count,
            uptime_secs: System::uptime(),
            volumes: self.volumes.then(crate::storage::volumes),
            #[cfg(target_os = "linux")]
            gpu_note: crate::linux::gpu_note(),
            #[cfg(not(target_os = "linux"))]
            gpu_note: None,
            all_processes: self.all_processes.then(|| {
                if self.users.is_none() || self.samples % 60 == 0 {
                    self.users = Some(sysinfo::Users::new_with_refreshed_list());
                }
                let users = self.users.as_ref().expect("just set");
                crate::procs::collect(&self.system, users)
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, cpu: f32, memory: u64) -> ProcessInfo {
        ProcessInfo {
            pid,
            name: format!("p{pid}"),
            cpu_percent: cpu,
            memory,
        }
    }

    #[test]
    fn the_busiest_processes_come_first_and_ties_go_to_memory() {
        let top = top_by_cpu(
            vec![p(1, 1.0, 10), p(2, 5.0, 10), p(3, 5.0, 99), p(4, 0.0, 1)],
            3,
        );
        let pids: Vec<u32> = top.iter().map(|x| x.pid).collect();
        assert_eq!(pids, [3, 2, 1]);
        assert_eq!(top_by_cpu(vec![p(1, 1.0, 1)], 0).len(), 0);
    }

    #[test]
    fn sensor_noise_is_ignored_when_picking_the_temperature() {
        assert_eq!(hottest([0.0, 45.5, 63.0, f32::NAN, 400.0]), Some(63.0));
        assert_eq!(hottest([0.0, -3.0]), None);
        assert_eq!(hottest([]), None);
    }

    #[test]
    fn fractions_stay_between_zero_and_one() {
        let s = Snapshot {
            mem_total: 200,
            mem_used: 50,
            swap_total: 0,
            swap_used: 5,
            disk_total: 10,
            disk_used: 99,
            ..Default::default()
        };
        assert_eq!(s.mem_fraction(), 0.25);
        assert_eq!(s.swap_fraction(), 0.0, "no swap at all");
        assert_eq!(s.disk_fraction(), 1.0, "clamped");
    }

    #[test]
    fn a_real_sample_of_this_machine_is_sane() {
        let mut sampler = Sampler::new(5);
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL * 2);
        let s = sampler.sample();
        assert!((0.0..=100.0).contains(&s.cpu_percent), "{}", s.cpu_percent);
        assert!(s.cpu_count >= 1);
        assert!(s.mem_total > 0 && s.mem_used <= s.mem_total);
        assert!(s.process_count > 0 && s.processes.len() <= 5);
        assert!(s
            .processes
            .windows(2)
            .all(|w| w[0].cpu_percent >= w[1].cpu_percent));
        assert!(s.uptime_secs > 0);
        assert_eq!(s.cpu_cores.len(), s.cpu_count);
        assert!(s.cpu_cores.iter().all(|c| (0.0..=100.0).contains(c)));
        assert_eq!(s.gpu_engines.len(), crate::accel::GPU_ENGINES.len());
    }
}
