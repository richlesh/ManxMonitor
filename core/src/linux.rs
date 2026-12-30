//! Linux readings for the Performance page, all without root:
//!
//! * Intel (i915, xe) and AMD (amdgpu) GPUs: the per-client engine counters
//!   the kernel publishes in `/proc/<pid>/fdinfo` (the same ones `nvtop` and
//!   `intel_gpu_top -p` use). Only the user's own processes can be read, so
//!   GPU work by other users is not counted. amdgpu's system-wide
//!   `gpu_busy_percent` is used for the renderer as well.
//! * Arm Mali (panthor, panfrost), Qualcomm Adreno (msm) and Raspberry Pi
//!   (v3d) GPUs: the same fdinfo counters. panthor and panfrost publish them
//!   only while the driver's `profiling` switch is on (root sets it:
//!   `echo 3 > /sys/class/drm/card0/device/profiling`; panfrost takes 1);
//!   until then their graphs read "n/a".
//! * NVIDIA GPUs: NVML (`libnvidia-ml.so`), loaded at run time.
//! * NPUs: every `/sys/class/accel` device. Intel NPUs report busy time in
//!   `npu_busy_time_us`; others are listed but read "n/a".
//!
//! * Power: the batteries' draw while discharging (`/sys/class/power_supply`).
//!   Desktops and boards without a battery read "n/a".
//!
//! Only panfrost (`vertex-tiler`) and v3d (`bin`) report a tiler engine;
//! elsewhere it is "n/a". On Intel GPUs encoding and decoding run on the
//! same video engine, so both graphs show it.

// Off Linux only the parsers are built, for their tests.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::accel::{npu_name, present, record, Engines, Reading, Unit};

/// One engine counter of one DRM client.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Counter {
    /// Busy nanoseconds, and how many engines of this class there are.
    Nanos { busy: u64, capacity: u64 },
    /// Busy GPU cycles and total GPU cycles (the xe driver).
    Cycles { busy: u64, total: u64 },
}

/// A DRM client: the device it uses and its engine counters.
#[derive(Debug, Clone, Default, PartialEq)]
struct Client {
    pdev: String,
    driver: String,
    engines: HashMap<String, Counter>,
}

/// Parse one `/proc/<pid>/fdinfo/<fd>` of a DRM file. Returns the client id
/// and its counters, or `None` for other files.
fn parse_fdinfo(text: &str) -> Option<(u64, Client)> {
    let mut id = None;
    let mut c = Client::default();
    let mut nanos = HashMap::new();
    let mut capacity = HashMap::new();
    let mut cycles = HashMap::new();
    let mut totals = HashMap::new();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let number = || value.split_whitespace().next()?.parse::<u64>().ok();
        if key == "drm-client-id" {
            id = number();
        } else if key == "drm-pdev" {
            c.pdev = value.to_string();
        } else if key == "drm-driver" {
            c.driver = value.to_string();
        } else if let Some(e) = key.strip_prefix("drm-engine-capacity-") {
            capacity.insert(e.to_string(), number()?);
        } else if let Some(e) = key.strip_prefix("drm-engine-") {
            nanos.insert(e.to_string(), number()?);
        } else if let Some(e) = key.strip_prefix("drm-total-cycles-") {
            totals.insert(e.to_string(), number()?);
        } else if let Some(e) = key.strip_prefix("drm-cycles-") {
            cycles.insert(e.to_string(), number()?);
        }
    }
    for (e, busy) in nanos {
        let capacity = capacity.get(&e).copied().unwrap_or(1).max(1);
        c.engines.insert(e, Counter::Nanos { busy, capacity });
    }
    for (e, busy) in cycles {
        if let Some(&total) = totals.get(&e) {
            c.engines.insert(e, Counter::Cycles { busy, total });
        }
    }
    Some((id?, c))
}

/// Busy percentage of one counter between two readings.
fn busy_percent(before: Counter, after: Counter, elapsed_ns: f64) -> Option<f32> {
    let p = match (before, after) {
        (Counter::Nanos { busy: b0, .. }, Counter::Nanos { busy: b1, capacity }) => {
            b1.checked_sub(b0)? as f64 / (elapsed_ns * capacity as f64) * 100.0
        }
        (
            Counter::Cycles {
                busy: b0,
                total: t0,
            },
            Counter::Cycles {
                busy: b1,
                total: t1,
            },
        ) => {
            let total = t1.checked_sub(t0)?;
            if total == 0 {
                return Some(0.0);
            }
            b1.checked_sub(b0)? as f64 / total as f64 * 100.0
        }
        _ => return None,
    };
    Some(p as f32)
}

/// Which of the page's graphs an engine class belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Renderer,
    Tiler,
    Encoder,
    Decoder,
    Scaler,
}

fn slots(engine: &str) -> &'static [Slot] {
    match engine {
        // i915, amdgpu, xe.
        "render" | "gfx" | "rcs" => &[Slot::Renderer],
        // panthor (one engine for everything), panfrost, msm.
        "panthor" | "fragment" | "gpu" => &[Slot::Renderer],
        // panfrost's vertex and tiler jobs, v3d's binner.
        "vertex-tiler" | "bin" => &[Slot::Tiler],
        // Intel's video engine both decodes and encodes.
        "video" | "vcs" => &[Slot::Encoder, Slot::Decoder],
        "video-enhance" | "vecs" => &[Slot::Scaler],
        e if e.starts_with("enc") => &[Slot::Encoder],
        e if e.starts_with("dec") => &[Slot::Decoder],
        _ => &[],
    }
}

/// Every DRM client of the processes we can read, by (device, client id).
/// Several file descriptors can share a client; it is counted once.
fn drm_clients() -> HashMap<(String, u64), Client> {
    let mut out = HashMap::new();
    let Ok(procs) = fs::read_dir("/proc") else {
        return out;
    };
    for p in procs.flatten() {
        let name = p.file_name();
        if !name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let Ok(fds) = fs::read_dir(p.path().join("fd")) else {
            continue; // another user's process
        };
        for fd in fds.flatten() {
            let is_drm = fs::read_link(fd.path())
                .map(|t| t.starts_with("/dev/dri/"))
                .unwrap_or(false);
            if !is_drm {
                continue;
            }
            let info = p.path().join("fdinfo").join(fd.file_name());
            if let Some((id, c)) = fs::read_to_string(info)
                .ok()
                .as_deref()
                .and_then(parse_fdinfo)
            {
                out.entry((c.pdev.clone(), id)).or_insert(c);
            }
        }
    }
    out
}

/// The kernel driver of a device directory (`.../device/driver` link).
fn driver_of(device: &Path) -> String {
    fs::read_link(device.join("driver"))
        .ok()
        .and_then(|t| t.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// The `device` folders of the GPUs (`/sys/class/drm/cardN`).
fn gpu_devices() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir("/sys/class/drm")
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.strip_prefix("card")
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        })
        .map(|e| e.path().join("device"))
        .collect();
    out.sort();
    out
}

/// A device's PCI address (`0000:03:00.0`), as fdinfo's `drm-pdev` gives it.
fn pdev_of(device: &Path) -> String {
    fs::canonicalize(device)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// The NPUs (`/sys/class/accel/accelN/device`), in order.
fn npu_devices() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir("/sys/class/accel")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path().join("device"))
        .collect();
    out.sort();
    out
}

fn read_u64(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The batteries' combined draw in watts while the machine runs on them
/// (`power_now`, or `current_now` times `voltage_now`). On mains power a
/// battery's numbers are its charging, not the machine's draw, so `None`.
pub fn power_watts() -> Option<f32> {
    let supplies = fs::read_dir("/sys/class/power_supply").ok()?;
    let mut total = None;
    for s in supplies.flatten() {
        let d = s.path();
        let read = |f: &str| fs::read_to_string(d.join(f)).unwrap_or_default();
        if let Some(w) = battery_watts(
            &read("type"),
            &read("status"),
            &read("power_now"),
            &read("current_now"),
            &read("voltage_now"),
        ) {
            *total.get_or_insert(0.0) += w;
        }
    }
    total
}

/// One power supply's draw, from its sysfs files (µW, µA, µV).
fn battery_watts(
    kind: &str,
    status: &str,
    power_uw: &str,
    current_ua: &str,
    voltage_uv: &str,
) -> Option<f32> {
    if kind.trim() != "Battery" || status.trim() != "Discharging" {
        return None;
    }
    let n = |s: &str| s.trim().parse::<f64>().ok().map(f64::abs);
    let uw = n(power_uw).or_else(|| Some(n(current_ua)? * n(voltage_uv)? / 1e6))?;
    Some((uw / 1e6) as f32)
}

/// The Performance page's GPU engines and NPUs.
pub struct Accel {
    clients: HashMap<(String, u64), Client>,
    npu_busy_us: Vec<Option<u64>>,
    at: Instant,
    #[cfg(target_os = "linux")]
    nvml: Option<nvml_wrapper::Nvml>,
}

impl Default for Accel {
    fn default() -> Self {
        Self {
            clients: drm_clients(),
            npu_busy_us: npu_devices()
                .iter()
                .map(|d| read_u64(&d.join("npu_busy_time_us")))
                .collect(),
            at: Instant::now(),
            #[cfg(target_os = "linux")]
            nvml: nvml_wrapper::Nvml::init().ok(),
        }
    }
}

impl Accel {
    pub fn read(&mut self) -> (Engines, Vec<Reading>) {
        let elapsed = self.at.elapsed();
        self.at = Instant::now();
        let elapsed_ns = elapsed.as_nanos().max(1) as f64;
        let mut e = Engines::default();

        // Engines the GPUs have, at 0 until a client shows they are busy.
        let pc = Unit::Percent;
        for dev in gpu_devices() {
            match driver_of(&dev).as_str() {
                "i915" | "xe" => {
                    for slot in [
                        &mut e.renderer,
                        &mut e.encoder,
                        &mut e.decoder,
                        &mut e.scaler,
                    ] {
                        present(slot, pc);
                    }
                }
                "msm" | "v3d" => present(&mut e.renderer, pc),
                // These report busy time only while profiling is on (panfrost:
                // 1; panthor: a bit mask, 2 or 3 for busy time).
                "panthor" | "panfrost" => {
                    if read_u64(&dev.join("profiling")).is_some_and(|p| p > 0) {
                        present(&mut e.renderer, pc);
                    }
                }
                "amdgpu" => {
                    for slot in [&mut e.renderer, &mut e.encoder, &mut e.decoder] {
                        present(slot, pc);
                    }
                    // The whole GPU's busy time; it shares the line of the
                    // client counters' `gfx` engine of the same device.
                    let busy = read_u64(&dev.join("gpu_busy_percent")).map(|p| p as f32);
                    record(&mut e.renderer, pc, &format!("{}/gfx", pdev_of(&dev)), busy);
                }
                _ => {}
            }
        }

        // Per device and engine (one line each), the busy share of all its
        // clients.
        let now = drm_clients();
        let mut busy: HashMap<(&str, &str), f32> = HashMap::new();
        for (key, c) in &now {
            let Some(before) = self.clients.get(key) else {
                continue; // new since the last reading
            };
            for (engine, &counter) in &c.engines {
                let Some(&prev) = before.engines.get(engine) else {
                    continue;
                };
                if let Some(p) = busy_percent(prev, counter, elapsed_ns) {
                    *busy.entry((c.pdev.as_str(), engine.as_str())).or_default() += p;
                }
            }
        }
        for ((pdev, engine), p) in busy {
            for slot in slots(engine) {
                let s = match slot {
                    Slot::Renderer => &mut e.renderer,
                    Slot::Tiler => &mut e.tiler,
                    Slot::Encoder => &mut e.encoder,
                    Slot::Decoder => &mut e.decoder,
                    Slot::Scaler => &mut e.scaler,
                };
                record(s, pc, &format!("{pdev}/{engine}"), Some(p));
            }
        }
        self.clients = now;

        // NVIDIA: one line per GPU (NVML reports each engine type as a whole).
        #[cfg(target_os = "linux")]
        if let Some(nvml) = &self.nvml {
            for i in 0..nvml.device_count().unwrap_or(0) {
                let Ok(d) = nvml.device_by_index(i) else {
                    continue;
                };
                let key = format!("nvidia{i}");
                let gpu = d.utilization_rates().ok().map(|u| u.gpu as f32);
                record(&mut e.renderer, pc, &key, gpu);
                let enc = d.encoder_utilization().ok().map(|u| u.utilization as f32);
                record(&mut e.encoder, pc, &key, enc);
                let dec = d.decoder_utilization().ok().map(|u| u.utilization as f32);
                record(&mut e.decoder, pc, &key, dec);
            }
        }

        // NPUs.
        let devices = npu_devices();
        let count = devices.len();
        let mut now_us = Vec::with_capacity(count);
        let npus = devices
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let us = read_u64(&d.join("npu_busy_time_us"));
                now_us.push(us);
                let before = self.npu_busy_us.get(i).copied().flatten();
                let value = match (before, us) {
                    (Some(b), Some(a)) => a
                        .checked_sub(b)
                        .map(|d| (d as f64 * 1000.0 / elapsed_ns * 100.0).clamp(0.0, 100.0) as f32),
                    (None, Some(_)) => Some(0.0),
                    _ => None,
                };
                let base = match driver_of(d).as_str() {
                    "intel_vpu" => "Intel NPU",
                    "amdxdna" => "AMD NPU",
                    _ => "NPU",
                };
                Reading {
                    name: npu_name(base, i, count),
                    unit: Unit::Percent,
                    value,
                    lines: Vec::new(),
                }
            })
            .collect();
        self.npu_busy_us = now_us;
        (e, npus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const I915: &str = "pos:\t0\nflags:\t02100002\nmnt_id:\t26\ndrm-driver:\ti915\n\
        drm-pdev:\t0000:00:02.0\ndrm-client-id:\t7\ndrm-engine-render:\t25662044495 ns\n\
        drm-engine-copy:\t0 ns\ndrm-engine-video:\t1000 ns\ndrm-engine-capacity-video:\t2\n\
        drm-engine-video-enhance:\t0 ns\n";

    const XE: &str = "drm-driver:\txe\ndrm-pdev:\t0000:03:00.0\ndrm-client-id:\t40\n\
        drm-cycles-rcs:\t500\ndrm-total-cycles-rcs:\t1000\n";

    #[test]
    fn fdinfo_of_i915_and_xe_parses() {
        let (id, c) = parse_fdinfo(I915).unwrap();
        assert_eq!(id, 7);
        assert_eq!(c.pdev, "0000:00:02.0");
        assert_eq!(c.driver, "i915");
        assert_eq!(
            c.engines["render"],
            Counter::Nanos {
                busy: 25662044495,
                capacity: 1
            }
        );
        assert_eq!(
            c.engines["video"],
            Counter::Nanos {
                busy: 1000,
                capacity: 2
            }
        );
        assert!(!c.engines.contains_key("capacity-video"));
        let (_, x) = parse_fdinfo(XE).unwrap();
        assert_eq!(
            x.engines["rcs"],
            Counter::Cycles {
                busy: 500,
                total: 1000
            }
        );
        assert_eq!(parse_fdinfo("pos:\t0\nflags:\t0\n"), None, "not a DRM file");
    }

    #[test]
    fn busy_time_becomes_a_percentage() {
        let n = |busy, capacity| Counter::Nanos { busy, capacity };
        assert_eq!(busy_percent(n(0, 1), n(500, 1), 1000.0), Some(50.0));
        assert_eq!(
            busy_percent(n(0, 2), n(500, 2), 1000.0),
            Some(25.0),
            "two engines"
        );
        assert_eq!(
            busy_percent(n(10, 1), n(5, 1), 1000.0),
            None,
            "counter went back"
        );
        let c = |busy, total| Counter::Cycles { busy, total };
        assert_eq!(busy_percent(c(0, 0), c(300, 1200), 1.0), Some(25.0));
        assert_eq!(busy_percent(c(0, 0), n(1, 1), 1.0), None);
    }

    const PANTHOR: &str = "drm-driver:\tpanthor\ndrm-client-id:\t12\n\
        drm-engine-panthor:\t4000000 ns\ndrm-cycles-panthor:\t3500000\n\
        drm-maxfreq-panthor:\t1000000000 Hz\ndrm-curfreq-panthor:\t216000000 Hz\n\
        drm-total-memory:\t9216 KiB\n";

    #[test]
    fn fdinfo_of_panthor_parses_without_a_pci_address() {
        let (id, c) = parse_fdinfo(PANTHOR).unwrap();
        assert_eq!(
            (id, c.pdev.as_str(), c.driver.as_str()),
            (12, "", "panthor")
        );
        assert_eq!(
            c.engines["panthor"],
            Counter::Nanos {
                busy: 4000000,
                capacity: 1
            }
        );
        assert_eq!(
            c.engines.len(),
            1,
            "frequencies and cycles without totals are not engines"
        );
        // Profiling off: only the frequencies, so no engines.
        let (_, off) = parse_fdinfo(
            "drm-driver:\tpanthor\ndrm-client-id:\t3\ndrm-curfreq-panthor:\t216000000 Hz\n",
        )
        .unwrap();
        assert!(off.engines.is_empty());
    }

    #[test]
    fn a_discharging_battery_gives_the_power_draw() {
        let w = |k, s, p, c, v| battery_watts(k, s, p, c, v);
        assert_eq!(
            w("Battery\n", "Discharging\n", "15500000\n", "", ""),
            Some(15.5)
        );
        // No power_now: current times voltage (2 A at 12 V).
        assert_eq!(
            w("Battery", "Discharging", "", "2000000", "12000000"),
            Some(24.0)
        );
        assert_eq!(
            w("Battery", "Charging", "15500000", "", ""),
            None,
            "on mains"
        );
        assert_eq!(
            w("Mains", "Discharging", "1", "", ""),
            None,
            "not a battery"
        );
        assert_eq!(w("Battery", "Discharging", "", "", ""), None);
    }

    #[test]
    fn engine_classes_map_to_graphs() {
        assert_eq!(slots("render"), [Slot::Renderer]);
        assert_eq!(slots("gfx"), [Slot::Renderer]);
        assert_eq!(slots("video"), [Slot::Encoder, Slot::Decoder]);
        assert_eq!(slots("vecs"), [Slot::Scaler]);
        assert_eq!(slots("enc_1"), [Slot::Encoder]);
        assert_eq!(slots("dec"), [Slot::Decoder]);
        assert_eq!(slots("panthor"), [Slot::Renderer]);
        assert_eq!(slots("fragment"), [Slot::Renderer]);
        assert_eq!(slots("vertex-tiler"), [Slot::Tiler]);
        assert_eq!(slots("bin"), [Slot::Tiler]);
        assert_eq!(slots("gpu"), [Slot::Renderer]);
        assert!(slots("copy").is_empty());
    }
}
