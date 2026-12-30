//! The diagnostic report (Help > Send Diagnostic Report): a plain-text
//! account of the machine and of every source the meters and graphs read,
//! for working out why one of them reads "n/a".
//!
//! It holds no serial numbers, hardware UUIDs, MAC or IP addresses, host
//! name or user name: only models, versions, drivers and what each reading
//! source answered.

use std::fmt::Write as _;

use crate::accel::{Reading, Unit};
use crate::sampler::Snapshot;

/// One line of the checklist: a meter or graph and what it showed.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// Where it is ("Summary: GPU meter", "CPU/GPU/NPU: Video Encoder").
    pub name: String,
    /// What it showed, or `None` for "n/a".
    pub value: Option<String>,
}

/// What the meters and graphs show for this snapshot, in page order.
pub fn checklist(s: &Snapshot) -> Vec<Check> {
    let check = |name: &str, value: Option<String>| Check {
        name: name.to_string(),
        value,
    };
    let pc = |v: f32| format!("{v:.1}%");
    let mut out = vec![
        check("Summary: CPU meter", Some(pc(s.cpu_percent))),
        check("Summary: GPU meter", s.gpu_percent.map(pc)),
        check(
            "Summary: Power meter",
            s.power_watts.map(|w| format!("{w:.1} W")),
        ),
        check(
            "Summary: Temperature meter",
            s.temperature_c.map(|t| format!("{t:.1} °C")),
        ),
        check(
            "CPU/GPU/NPU: CPU cores",
            (!s.cpu_cores.is_empty()).then(|| format!("{} cores", s.cpu_cores.len())),
        ),
    ];
    let reading = |r: &Reading| {
        r.value.map(|v| match r.unit {
            Unit::Percent => pc(v),
            Unit::Watts => format!("{v:.2} W"),
        })
    };
    for r in &s.gpu_engines {
        out.push(check(&format!("CPU/GPU/NPU: {}", r.name), reading(r)));
    }
    if s.npus.is_empty() {
        out.push(check("CPU/GPU/NPU: NPU", None));
    }
    for r in &s.npus {
        out.push(check(&format!("CPU/GPU/NPU: {}", r.name), reading(r)));
    }
    out
}

/// The checklist as text: `[x]` marks what reads n/a.
pub fn checklist_text(checks: &[Check]) -> String {
    let width = checks
        .iter()
        .map(|c| c.name.chars().count())
        .max()
        .unwrap_or(0);
    let mut t = String::new();
    for c in checks {
        let (mark, value) = match &c.value {
            Some(v) => (' ', v.as_str()),
            None => ('x', "n/a"),
        };
        let _ = writeln!(t, "[{mark}] {:<width$}  {value}", c.name);
    }
    t
}

/// The whole report. `snapshot` should be a second sample (rates and busy
/// times are measured between two).
pub fn report(app: &str, version: &str, snapshot: &Snapshot, when: &str) -> String {
    let mut t = String::new();
    let _ = writeln!(t, "{app} {version} diagnostic report");
    let _ = writeln!(t, "Made {when}");
    let _ = writeln!(t);

    let checks = checklist(snapshot);
    let missing = checks.iter().filter(|c| c.value.is_none()).count();
    section(&mut t, "Checklist ([x] = reads n/a)");
    let _ = writeln!(t, "{missing} of {} read n/a.\n", checks.len());
    t.push_str(&checklist_text(&checks));
    let _ = writeln!(t);
    if let Some(note) = &snapshot.gpu_note {
        let _ = writeln!(t, "Note: {note}\n");
    }

    section(&mut t, "System");
    pairs(&mut t, &system(snapshot));

    section(&mut t, "Temperature sensors (sysinfo)");
    let comps = sysinfo::Components::new_with_refreshed_list();
    if comps.list().is_empty() {
        let _ = writeln!(t, "None reported.");
    }
    let mut comps: Vec<_> = comps.list().iter().collect();
    comps.sort_by(|a, b| a.label().cmp(b.label()));
    for c in comps {
        let temp = c
            .temperature()
            .map(|v| format!("{v:.1} °C"))
            .unwrap_or_else(|| "no reading".into());
        let _ = writeln!(t, "{}: {temp}", c.label());
    }
    let _ = writeln!(t);

    for (title, lines) in platform() {
        section(&mut t, &title);
        pairs(&mut t, &lines);
    }
    t
}

fn section(t: &mut String, title: &str) {
    let _ = writeln!(t, "== {title} ==");
}

fn pairs(t: &mut String, lines: &[(String, String)]) {
    for (k, v) in lines {
        if v.contains('\n') {
            let _ = writeln!(t, "{k}:");
            for l in v.lines() {
                let _ = writeln!(t, "    {l}");
            }
        } else {
            let _ = writeln!(t, "{k}: {v}");
        }
    }
    let _ = writeln!(t);
}

fn system(s: &Snapshot) -> Vec<(String, String)> {
    use sysinfo::System;
    let mut sys = System::new();
    sys.refresh_cpu_all();
    let cpu = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .unwrap_or_default();
    let or = |v: Option<String>| v.unwrap_or_else(|| "unknown".into());
    vec![
        ("OS".into(), or(System::long_os_version())),
        ("OS version".into(), or(System::os_version())),
        ("Kernel".into(), or(System::kernel_version())),
        ("Architecture".into(), std::env::consts::ARCH.to_string()),
        ("CPU".into(), cpu),
        ("Logical processors".into(), s.cpu_count.to_string()),
        (
            "Physical cores".into(),
            or(System::physical_core_count().map(|n| n.to_string())),
        ),
        ("Memory".into(), crate::format::bytes(s.mem_total)),
        ("Uptime".into(), crate::format::uptime(s.uptime_secs)),
    ]
}

/// One line of program output, or why there is none.
#[allow(dead_code)]
fn output(program: &str, args: &[&str]) -> String {
    match crate::info::run(program, args) {
        Ok(o) if o.trim().is_empty() => "(no output)".into(),
        Ok(o) => o.trim().to_string(),
        Err(e) => format!("not available ({e})"),
    }
}

#[cfg(target_os = "macos")]
fn platform() -> Vec<(String, Vec<(String, String)>)> {
    let mut sw = vec![
        ("sw_vers".into(), output("sw_vers", &[])),
        ("Model".into(), output("sysctl", &["-n", "hw.model"])),
    ];
    // The GPU's model, cores and Metal support (no display serials).
    let gpus = crate::info::run("system_profiler", &["-json", "SPDisplaysDataType"])
        .ok()
        .and_then(|o| serde_json::from_str::<serde_json::Value>(&o).ok());
    for (i, g) in gpus
        .as_ref()
        .and_then(|v| v["SPDisplaysDataType"].as_array())
        .into_iter()
        .flatten()
        .enumerate()
    {
        let field = |k: &str| g[k].as_str().unwrap_or("").to_string();
        sw.push((
            format!("GPU {i}"),
            format!(
                "{} · {} cores · {} · {}",
                field("sppci_model"),
                field("sppci_cores"),
                field("spdisplays_mtlgpufamilysupport"),
                field("spdisplays_vendor"),
            ),
        ));
    }
    vec![
        ("macOS".into(), sw),
        (
            "Reading sources (macOS)".into(),
            crate::macos::diagnostics(),
        ),
    ]
}

#[cfg(target_os = "linux")]
fn platform() -> Vec<(String, Vec<(String, String)>)> {
    vec![(
        "Reading sources (Linux)".into(),
        crate::linux::diagnostics(),
    )]
}

#[cfg(target_os = "windows")]
fn platform() -> Vec<(String, Vec<(String, String)>)> {
    let ps = |script: &str| {
        output(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", script],
        )
    };
    let windows = vec![
        (
            "Windows".into(),
            ps("(Get-CimInstance Win32_OperatingSystem | \
                ForEach-Object { \"$($_.Caption) $($_.Version) build $($_.BuildNumber) $($_.OSArchitecture)\" })"),
        ),
        (
            "Video controllers".into(),
            ps("Get-CimInstance Win32_VideoController | ForEach-Object { \
                \"$($_.Name) · driver $($_.DriverVersion) ($($_.DriverDate)) · $($_.VideoProcessor)\" }"),
        ),
        (
            "Batteries".into(),
            ps("$b = Get-CimInstance Win32_Battery; if ($b) { $b | ForEach-Object { \
                \"$($_.Name) · status $($_.BatteryStatus) · $($_.EstimatedChargeRemaining)%\" } } \
                else { 'none' }"),
        ),
    ];
    vec![
        ("Windows".into(), windows),
        (
            "Reading sources (Windows)".into(),
            crate::windows::diagnostics(),
        ),
    ]
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn platform() -> Vec<(String, Vec<(String, String)>)> {
    Vec::new()
}

/// `2026-12-30 10:20:36 UTC` for a number of seconds since 1970.
pub fn utc_time(secs: u64) -> String {
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (y, m, d) = civil(days as i64);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 as a calendar date (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(name: &str, unit: Unit, value: Option<f32>) -> Reading {
        Reading {
            name: name.into(),
            unit,
            value,
            lines: Vec::new(),
        }
    }

    fn snap() -> Snapshot {
        Snapshot {
            cpu_percent: 23.44,
            cpu_count: 8,
            cpu_cores: vec![1.0; 8],
            gpu_percent: None,
            power_watts: Some(12.5),
            temperature_c: None,
            gpu_engines: vec![
                reading("Renderer", Unit::Percent, Some(4.0)),
                reading("Tiler", Unit::Percent, None),
                reading("Media Scaler", Unit::Watts, Some(0.025)),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn the_checklist_marks_what_reads_na() {
        let c = checklist(&snap());
        let na: Vec<&str> = c
            .iter()
            .filter(|c| c.value.is_none())
            .map(|c| c.name.as_str())
            .collect();
        assert_eq!(
            na,
            [
                "Summary: GPU meter",
                "Summary: Temperature meter",
                "CPU/GPU/NPU: Tiler",
                "CPU/GPU/NPU: NPU"
            ]
        );
        let text = checklist_text(&c);
        assert!(
            text.contains("[ ] Summary: CPU meter          23.4%"),
            "{text}"
        );
        assert!(
            text.contains("[x] Summary: GPU meter          n/a"),
            "{text}"
        );
        assert!(
            text.contains("[ ] CPU/GPU/NPU: Media Scaler   0.03 W"),
            "{text}"
        );
    }

    #[test]
    fn the_report_has_the_checklist_and_this_machine() {
        let r = report("ManxMonitor", "1.2.3", &snap(), &utc_time(0));
        assert!(r.starts_with("ManxMonitor 1.2.3 diagnostic report\nMade 1970-01-01 00:00:00 UTC"));
        assert!(r.contains("4 of 9 read n/a."), "{r}");
        assert!(r.contains("== System =="));
        assert!(r.contains(&format!("Architecture: {}", std::env::consts::ARCH)));
        assert!(r.contains("== Reading sources"), "{r}");
        // No host or user name.
        let host = sysinfo::System::host_name().unwrap_or_default();
        if host.len() > 3 {
            assert!(!r.contains(&host), "host name in the report");
        }
    }

    #[test]
    fn times_are_utc_calendar_dates() {
        assert_eq!(utc_time(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc_time(1_798_626_036), "2026-12-30 10:20:36 UTC");
        assert_eq!(utc_time(951_782_400), "2000-02-29 00:00:00 UTC");
    }
}
