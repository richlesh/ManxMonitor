//! Turns what the sampler read into what the Summary and Performance pages
//! show: formatted strings, LED fractions and chart paths. No window is involved, so it can
//! run on the sampling thread and be tested on its own.

use manxmonitor_core::{chart, format, History, Reading, Snapshot, Unit};
use slint::SharedString;

use crate::app::{CardInfo, PerfGraph, ProcessRow, Summary};

/// Points kept for each chart (at one update a second: two minutes).
pub const HISTORY_LEN: usize = 120;
/// The top of the temperature scale on the CPU chart, in °C.
pub const TEMP_MAX_C: f32 = 110.0;
/// The top of the Power meter, in watts. Max and Ultra Macs can draw more
/// under full load; the meter then stays full.
pub const POWER_MAX_W: f32 = 150.0;
/// The network bar is scaled to the fastest recent rate, but never to less
/// than this, so a trickle doesn't fill it.
const MIN_NET_SCALE: u64 = 100 * 1024;

/// Everything one update puts on the page.
pub struct Update {
    pub summary: Summary,
    pub processes: Vec<ProcessRow>,
    pub cards: Vec<CardInfo>,
    pub perf: Perf,
}

/// The Performance page's charts.
pub struct Perf {
    pub cores: Vec<Graph>,
    pub gpu: Vec<Graph>,
    /// Why the GPU graphs read n/a, when that is known.
    pub gpu_note: SharedString,
    pub npu: Vec<Graph>,
}

/// One Performance chart. Like the Slint `PerfGraph`, but it can be sent
/// from the sampling thread (a Slint model can't); see [`Graph::into_slint`].
#[derive(Debug, Clone)]
pub struct Graph {
    pub title: SharedString,
    pub value: SharedString,
    /// One path per engine; a single path when there is one engine.
    pub lines: Vec<SharedString>,
    pub top: SharedString,
    pub available: bool,
}

impl Graph {
    pub fn into_slint(self) -> PerfGraph {
        PerfGraph {
            title: self.title,
            value: self.value,
            lines: slint::ModelRc::new(slint::VecModel::from(self.lines)),
            top: self.top,
            available: self.available,
        }
    }
}

/// The smallest top of a chart in watts, so idle engines don't fill it
/// with noise.
const MIN_WATTS_SCALE: f32 = 1.0;

/// The smallest 1, 2 or 5 times a power of ten that is at least `v`.
pub(crate) fn nice_ceiling(v: f32) -> f32 {
    let v = if v.is_finite() && v > 0.0 { v } else { 1.0 };
    let base = 10f32.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|m| m * base)
        .find(|&x| x >= v * 0.9999)
        .unwrap_or(10.0 * base)
}

/// One chart's history: the graph's value, and each engine's own when
/// the OS reports them separately.
struct Chart {
    main: History,
    /// By engine key, sorted. An engine that stops reporting reads 0.
    engines: Vec<(String, History)>,
}

/// A set of charts that can grow or shrink with the readings (cores,
/// engines and NPUs don't change while running, but stay safe if they do).
struct Charts(Vec<Chart>);

impl Charts {
    fn push(&mut self, readings: &[Reading]) {
        let n = readings.len();
        self.0.resize_with(n, || Chart {
            main: History::new(HISTORY_LEN),
            engines: Vec::new(),
        });
        self.0.truncate(n);
        for (c, r) in self.0.iter_mut().zip(readings) {
            c.main.push(r.value.unwrap_or(0.0));
            for (key, _) in &r.lines {
                if !c.engines.iter().any(|(k, _)| k == key) {
                    c.engines.push((key.clone(), History::new(HISTORY_LEN)));
                    c.engines.sort_by(|a, b| a.0.cmp(&b.0));
                }
            }
            for (key, h) in &mut c.engines {
                let v = r.lines.iter().find(|(k, _)| k == key).map_or(0.0, |l| l.1);
                h.push(v);
            }
        }
    }

    /// One chart per reading, scaled to 100% or to the recent peak in watts,
    /// with a line per engine when there are several.
    fn graphs(&self, readings: &[Reading], percent_top: &str) -> Vec<Graph> {
        readings
            .iter()
            .zip(&self.0)
            .map(|(r, c)| {
                let several = c.engines.len() > 1;
                let series: Vec<Vec<f32>> = if several {
                    c.engines.iter().map(|(_, h)| h.to_vec()).collect()
                } else {
                    vec![c.main.to_vec()]
                };
                let latest: Vec<f32> = if several {
                    c.engines
                        .iter()
                        .map(|(_, h)| h.last().unwrap_or(0.0))
                        .collect()
                } else {
                    vec![r.value.unwrap_or(0.0)]
                };
                let (max, top, show): (f32, String, fn(f32) -> String) = match r.unit {
                    Unit::Percent => (100.0, percent_top.to_string(), |v| format!("{v:.0}%")),
                    Unit::Watts => {
                        let peak = series
                            .iter()
                            .flatten()
                            .copied()
                            .fold(MIN_WATTS_SCALE, f32::max);
                        let max = nice_ceiling(peak);
                        (max, format!("{max} W"), format::watts)
                    }
                };
                let value: Vec<String> = latest.into_iter().map(show).collect();
                Graph {
                    title: r.name.clone().into(),
                    value: value.join(" · ").into(),
                    lines: series
                        .iter()
                        .map(|v| chart::line_path(v, c.main.capacity(), max).into())
                        .collect(),
                    top: top.into(),
                    available: r.value.is_some(),
                }
            })
            .collect()
    }
}

/// The recent values the charts draw, and the counter in the status line.
pub struct Monitor {
    cpu: History,
    temp: History,
    mem: History,
    net: History,
    cores: Charts,
    gpu: Charts,
    npu: Charts,
    updates: u64,
}

impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}

impl Monitor {
    pub fn new() -> Self {
        Self {
            cpu: History::new(HISTORY_LEN),
            temp: History::new(HISTORY_LEN),
            mem: History::new(HISTORY_LEN),
            net: History::new(HISTORY_LEN),
            cores: Charts(Vec::new()),
            gpu: Charts(Vec::new()),
            npu: Charts(Vec::new()),
            updates: 0,
        }
    }

    /// Record a snapshot and describe the page for it. `interval_ms` is how
    /// often updates come (shown in the status line).
    pub fn update(&mut self, snap: &Snapshot, interval_ms: u64) -> Update {
        self.updates += 1;
        self.cpu.push(snap.cpu_percent);
        // With no sensor the temperature line sits at the bottom.
        self.temp.push(snap.temperature_c.unwrap_or(0.0));
        self.mem.push(snap.mem_used as f32);
        let net_now = snap.net_rx_per_sec + snap.net_tx_per_sec;
        self.net.push(net_now as f32);

        let cpu = self.cpu.to_vec();
        let temp = self.temp.to_vec();
        let mem = self.mem.to_vec();
        let mem_max = snap.mem_total.max(1) as f32;
        let cap = self.cpu.capacity();

        let temp_text = snap
            .temperature_c
            .map(format::celsius)
            .unwrap_or_else(|| "n/a".to_string());
        let summary = Summary {
            led_title: format!("CPU {}", format::percent(snap.cpu_percent)).into(),
            cpu_fraction: snap.cpu_percent / 100.0,
            cpu_text: format::percent(snap.cpu_percent).into(),
            mem_fraction: snap.mem_fraction(),
            mem_text: format!("{:.0}%", snap.mem_fraction() * 100.0).into(),
            swap_fraction: snap.swap_fraction(),
            swap_text: if snap.swap_total == 0 {
                "none".into()
            } else {
                format!("{:.0}%", snap.swap_fraction() * 100.0).into()
            },
            gpu_fraction: snap.gpu_percent.unwrap_or(0.0) / 100.0,
            gpu_available: snap.gpu_percent.is_some(),
            gpu_text: snap
                .gpu_percent
                .map(|p| format!("{p:.0}%"))
                .unwrap_or_else(|| "n/a".to_string())
                .into(),
            power_fraction: (snap.power_watts.unwrap_or(0.0) / POWER_MAX_W).clamp(0.0, 1.0),
            power_available: snap.power_watts.is_some(),
            power_text: snap
                .power_watts
                .map(|w| format!("{w:.0} W"))
                .unwrap_or_else(|| "n/a".to_string())
                .into(),
            temp_fraction: (snap.temperature_c.unwrap_or(0.0) / TEMP_MAX_C).clamp(0.0, 1.0),
            temp_available: snap.temperature_c.is_some(),
            temp_text: temp_text.clone().into(),
            overview_value: format!("{:.0}%", snap.cpu_percent).into(),
            cpu_line: chart::line_path(&cpu, cap, 100.0).into(),
            cpu_area: chart::area_path(&cpu, cap, 100.0).into(),
            temp_line: chart::line_path(&temp, cap, TEMP_MAX_C).into(),
            overview_footer: format!(
                "{} logical processors · {} · {}",
                snap.cpu_count,
                format::percent(snap.cpu_percent),
                temp_text
            )
            .into(),
            top_title: format!("TOP {} CPU PROCESSES", snap.processes.len().max(1)).into(),
            mem_value: format!(
                "{} / {}",
                format::bytes(snap.mem_used),
                format::bytes(snap.mem_total)
            )
            .into(),
            mem_percent: format::percent(snap.mem_fraction() * 100.0).into(),
            mem_line: chart::line_path(&mem, cap, mem_max).into(),
            mem_area: chart::area_path(&mem, cap, mem_max).into(),
            mem_axis_top: format::bytes(snap.mem_total).into(),
            mem_axis_mid: format::bytes(snap.mem_total / 2).into(),
            mem_footer_left: format!("Available {}", format::bytes(snap.mem_available)).into(),
            mem_footer_right: format!("Swap {}", format::bytes(snap.swap_used)).into(),
            status: format!(
                "{} processes · up {} · updated every {} s · update {}",
                snap.process_count,
                format::uptime(snap.uptime_secs),
                interval_ms as f32 / 1000.0,
                self.updates
            )
            .into(),
        };

        let busiest = snap
            .processes
            .iter()
            .map(|p| p.cpu_percent)
            .fold(0.0_f32, f32::max);
        let processes = snap
            .processes
            .iter()
            .map(|p| ProcessRow {
                pid: p.pid.to_string().into(),
                name: SharedString::from(p.name.as_str()),
                cpu: format::percent(p.cpu_percent).into(),
                memory: format::bytes(p.memory).into(),
                heat: if busiest > 0.0 {
                    p.cpu_percent / busiest
                } else {
                    0.0
                },
            })
            .collect();

        let net_scale = self
            .net
            .to_vec()
            .into_iter()
            .fold(MIN_NET_SCALE as f32, f32::max);
        let cards = vec![
            CardInfo {
                title: "Network".into(),
                value: format::rate(net_now).into(),
                detail: format!(
                    "Down {} · Up {}",
                    format::rate(snap.net_rx_per_sec),
                    format::rate(snap.net_tx_per_sec)
                )
                .into(),
                fraction: (net_now as f32 / net_scale).clamp(0.0, 1.0),
                kind: 0,
            },
            CardInfo {
                title: "Disk Space".into(),
                value: format::percent(snap.disk_fraction() * 100.0).into(),
                detail: format!(
                    "{} of {} used",
                    format::bytes(snap.disk_used),
                    format::bytes(snap.disk_total)
                )
                .into(),
                fraction: snap.disk_fraction(),
                kind: 1,
            },
            CardInfo {
                title: "Swap".into(),
                value: if snap.swap_total == 0 {
                    "none".into()
                } else {
                    format::percent(snap.swap_fraction() * 100.0).into()
                },
                detail: format!(
                    "{} of {} used",
                    format::bytes(snap.swap_used),
                    format::bytes(snap.swap_total)
                )
                .into(),
                fraction: snap.swap_fraction(),
                kind: 2,
            },
            CardInfo {
                title: "Processes".into(),
                value: snap.process_count.to_string().into(),
                detail: format!(
                    "Up {} · {} cores",
                    format::uptime(snap.uptime_secs),
                    snap.cpu_count
                )
                .into(),
                fraction: snap.cpu_percent / 100.0,
                kind: 3,
            },
        ];

        let cores: Vec<Reading> = snap
            .cpu_cores
            .iter()
            .enumerate()
            .map(|(i, &p)| Reading {
                name: format!("Core {}", i + 1),
                unit: Unit::Percent,
                value: Some(p),
                lines: Vec::new(),
            })
            .collect();
        self.cores.push(&cores);
        // The whole GPU first, where the OS reports it (macOS), so a GPU busy
        // with compute work (which no engine shows) is still accounted for.
        let mut gpu: Vec<Reading> = snap
            .gpu_total
            .map(|v| Reading {
                name: "GPU Total".into(),
                unit: Unit::Percent,
                value: Some(v),
                lines: Vec::new(),
            })
            .into_iter()
            .collect();
        gpu.extend(snap.gpu_engines.iter().cloned());
        self.gpu.push(&gpu);
        self.npu.push(&snap.npus);
        let perf = Perf {
            // Small core charts are all 0–100%; no label needed.
            cores: self.cores.graphs(&cores, ""),
            gpu: self.gpu.graphs(&gpu, "100%"),
            gpu_note: snap.gpu_note.clone().unwrap_or_default().into(),
            npu: self.npu.graphs(&snap.npus, "100%"),
        };

        Update {
            summary,
            processes,
            cards,
            perf,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use manxmonitor_core::ProcessInfo;

    fn reading(name: &str, unit: Unit, value: Option<f32>) -> Reading {
        Reading {
            name: name.into(),
            unit,
            value,
            lines: Vec::new(),
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            cpu_cores: vec![10.0, 90.0],
            gpu_engines: vec![
                reading("Renderer", Unit::Percent, Some(40.0)),
                reading("Tiler", Unit::Percent, None),
                reading("Video Encoder", Unit::Watts, Some(1.7)),
                reading("Video Decoder", Unit::Watts, None),
                reading("Media Scaler", Unit::Watts, Some(0.025)),
            ],
            npus: vec![reading("Neural Engine", Unit::Watts, Some(3.2))],
            cpu_percent: 35.2,
            cpu_count: 18,
            mem_total: 128 << 30,
            mem_used: 64 << 30,
            mem_available: 60 << 30,
            swap_total: 8 << 30,
            swap_used: 2 << 30,
            temperature_c: Some(55.0),
            gpu_percent: Some(12.4),
            power_watts: Some(75.0),
            net_rx_per_sec: 20 * 1024,
            net_tx_per_sec: 2 * 1024,
            disk_total: 1000,
            disk_used: 250,
            processes: vec![
                ProcessInfo {
                    pid: 7,
                    name: "busy".into(),
                    cpu_percent: 10.0,
                    memory: 5 << 20,
                },
                ProcessInfo {
                    pid: 8,
                    name: "calm".into(),
                    cpu_percent: 2.5,
                    memory: 1 << 20,
                },
            ],
            process_count: 321,
            uptime_secs: 3 * 3600,
            all_processes: None,
            volumes: None,
            gpu_note: None,
            gpu_total: None,
        }
    }

    #[test]
    fn the_whole_gpu_leads_the_engines_where_the_os_reports_it() {
        let mut snap = snapshot();
        // Without a whole-GPU reading the five engines are the whole row.
        let u = Monitor::new().update(&snap, 1000);
        let titles: Vec<String> = u.perf.gpu.iter().map(|g| g.title.to_string()).collect();
        assert_eq!(
            titles,
            [
                "Renderer",
                "Tiler",
                "Video Encoder",
                "Video Decoder",
                "Media Scaler"
            ]
        );
        // A busy GPU with quiet engines (compute work): the total shows it.
        snap.gpu_total = Some(82.0);
        let mut m = Monitor::new();
        let u = m.update(&snap, 1000);
        assert_eq!(u.perf.gpu.len(), 6);
        assert_eq!(u.perf.gpu[0].title, "GPU Total");
        assert_eq!(u.perf.gpu[0].value, "82%");
        assert!(u.perf.gpu[0].available);
        assert_eq!(u.perf.gpu[1].title, "Renderer");
        // Each graph keeps its own history as the row changes size.
        snap.gpu_total = None;
        assert_eq!(m.update(&snap, 1000).perf.gpu.len(), 5);
    }

    #[test]
    fn the_meters_and_headings_describe_the_snapshot() {
        let u = Monitor::new().update(&snapshot(), 1000);
        let s = &u.summary;
        assert_eq!(s.led_title, "CPU 35.2%");
        assert_eq!(s.cpu_fraction, 0.352);
        assert_eq!(s.mem_fraction, 0.5);
        assert_eq!(s.mem_text, "50%");
        assert_eq!(s.swap_text, "25%");
        assert!(s.temp_available);
        assert_eq!(s.temp_text, "55.0 °C");
        assert_eq!(s.temp_fraction, 0.5);
        assert!(s.gpu_available && s.power_available);
        assert_eq!(s.gpu_text, "12%");
        assert!((s.gpu_fraction - 0.124).abs() < 1e-6);
        assert_eq!(s.power_text, "75 W");
        assert_eq!(s.power_fraction, 0.5, "of {POWER_MAX_W} W");
        assert_eq!(s.top_title, "TOP 2 CPU PROCESSES");
        assert_eq!(s.mem_value, "64.0 GB / 128.0 GB");
        assert_eq!(s.mem_footer_left, "Available 60.0 GB");
        assert!(s
            .status
            .starts_with("321 processes · up 3h 0m · updated every 1 s"));
    }

    #[test]
    fn the_performance_charts_follow_the_readings() {
        let mut m = Monitor::new();
        m.update(&snapshot(), 1000);
        let p = m.update(&snapshot(), 1000).perf;
        let titles: Vec<String> = p.cores.iter().map(|g| g.title.to_string()).collect();
        assert_eq!(titles, ["Core 1", "Core 2"]);
        assert_eq!(p.cores[1].value, "90%");
        assert_eq!(p.cores[1].top, "", "core charts have no scale label");
        assert_eq!(p.cores[1].lines.len(), 1);
        assert!(p.cores[1].lines[0].ends_with(&format!("L {:.1} 10.0", chart::VIEW_W)));

        assert_eq!(p.gpu.len(), 5);
        assert_eq!(
            (p.gpu[0].value.as_str(), p.gpu[0].top.as_str()),
            ("40%", "100%")
        );
        assert!(p.gpu[0].lines[0].ends_with(&format!("L {:.1} 60.0", chart::VIEW_W)));
        assert!(!p.gpu[1].available, "no tiler reading");
        assert_eq!(
            (p.gpu[2].value.as_str(), p.gpu[2].top.as_str()),
            ("1.7 W", "2 W")
        );
        assert_eq!(
            (p.gpu[4].value.as_str(), p.gpu[4].top.as_str()),
            ("25 mW", "1 W"),
            "never scaled below 1 W"
        );
        assert_eq!(p.npu.len(), 1);
        assert_eq!(
            (p.npu[0].value.as_str(), p.npu[0].top.as_str()),
            ("3.2 W", "5 W")
        );
    }

    #[test]
    fn engines_reported_separately_get_a_line_each() {
        let mut snap = snapshot();
        snap.gpu_engines[2] = Reading {
            name: "Video Encoder".into(),
            unit: Unit::Percent,
            value: Some(100.0),
            lines: vec![("AVE0".into(), 100.0), ("AVE1".into(), 50.0)],
        };
        let mut m = Monitor::new();
        let one = m.update(&snap, 1000).perf;
        assert_eq!(one.gpu[2].lines.len(), 2);
        assert_eq!(one.gpu[2].value, "100% · 50%", "in engine order");
        assert!(
            one.gpu[2].lines[1].ends_with("50.0"),
            "{}",
            one.gpu[2].lines[1]
        );
        assert_eq!(one.gpu[0].lines.len(), 1, "a single engine has one line");

        // An engine that stops reporting stays on the chart at 0.
        snap.gpu_engines[2].lines.pop();
        let two = m.update(&snap, 1000).perf;
        assert_eq!(two.gpu[2].value, "100% · 0%");
        assert!(
            two.gpu[2].lines[1].ends_with("100.0"),
            "{}",
            two.gpu[2].lines[1]
        );
    }

    #[test]
    fn watt_scales_round_up_to_1_2_or_5() {
        let tops: Vec<f32> = [1.0, 1.7, 2.0, 3.2, 7.0, 12.0, 0.3]
            .iter()
            .map(|&v| nice_ceiling(v))
            .collect();
        assert_eq!(tops, [1.0, 2.0, 2.0, 5.0, 10.0, 20.0, 0.5]);
    }

    #[test]
    fn the_charts_grow_by_one_point_per_update() {
        let mut m = Monitor::new();
        let one = m.update(&snapshot(), 1000).summary.cpu_line.to_string();
        let two = m.update(&snapshot(), 1000).summary.cpu_line.to_string();
        assert_eq!(one.matches('L').count(), 0, "a single point is just M");
        assert_eq!(two.matches('L').count(), 1);
        assert!(
            two.ends_with(&format!("L {:.1} 64.8", chart::VIEW_W)),
            "{two}"
        );
    }

    #[test]
    fn the_process_rows_are_tinted_by_how_busy_they_are() {
        let u = Monitor::new().update(&snapshot(), 1000);
        assert_eq!(u.processes.len(), 2);
        assert_eq!(u.processes[0].name, "busy");
        assert_eq!(u.processes[0].cpu, "10.0%");
        assert_eq!(u.processes[0].memory, "5.0 MB");
        assert_eq!(u.processes[0].heat, 1.0);
        assert_eq!(u.processes[1].heat, 0.25);
    }

    #[test]
    fn four_cards_follow_the_snapshot() {
        let u = Monitor::new().update(&snapshot(), 1000);
        let titles: Vec<String> = u.cards.iter().map(|c| c.title.to_string()).collect();
        assert_eq!(titles, ["Network", "Disk Space", "Swap", "Processes"]);
        assert_eq!(u.cards[0].value, "22.0 KB/s");
        assert_eq!(u.cards[0].fraction, 0.22, "of the 100 KB/s minimum scale");
        assert_eq!(u.cards[1].fraction, 0.25);
        assert_eq!(u.cards[3].value, "321");
    }

    #[test]
    fn a_machine_with_no_sensor_or_swap_is_shown_plainly() {
        let snap = Snapshot {
            temperature_c: None,
            gpu_percent: None,
            power_watts: None,
            npus: Vec::new(),
            swap_total: 0,
            swap_used: 0,
            ..snapshot()
        };
        let u = Monitor::new().update(&snap, 2000);
        assert!(!u.summary.temp_available);
        assert_eq!(u.summary.temp_text, "n/a");
        assert!(!u.summary.gpu_available && !u.summary.power_available);
        assert_eq!(u.summary.gpu_text, "n/a");
        assert_eq!(u.summary.power_text, "n/a");
        assert!(u.perf.npu.is_empty());
        assert_eq!(u.summary.swap_text, "none");
        assert_eq!(u.cards[2].value, "none");
        assert!(u.summary.status.contains("updated every 2 s"));
    }

    #[test]
    fn an_idle_machine_has_untinted_rows() {
        let mut snap = snapshot();
        snap.processes.iter_mut().for_each(|p| p.cpu_percent = 0.0);
        let u = Monitor::new().update(&snap, 1000);
        assert!(u.processes.iter().all(|p| p.heat == 0.0));
    }
}
