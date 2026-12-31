//! The menu-bar / system-tray icon's picture. Pure: samples in, an RGBA
//! buffer out, so it is tested without a window or an OS tray.
//!
//! * [`TrayMode`]: what the icon shows (graph or LED bar of one metric).
//! * [`TrayFeed`]: keeps the recent values of each metric from the sampler's
//!   [`Snapshot`]s, and remembers which metrics this machine has.
//! * [`render`]: [`TrayData`] + [`Style`] to an [`Icon`] (straight RGBA, 8 bits).

use manxmonitor_core::{History, Snapshot};

use crate::monitor::{nice_ceiling, HISTORY_LEN, TEMP_MAX_C};

/// What the tray icon shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayMode {
    CpuGraph,
    CpuLed,
    CoreLeds,
    MemGraph,
    TempGraph,
    PowerGraph,
    GpuGraph,
    GpuLed,
}

impl TrayMode {
    /// Every mode, in menu order.
    pub const ALL: [TrayMode; 8] = [
        TrayMode::CpuGraph,
        TrayMode::CpuLed,
        TrayMode::CoreLeds,
        TrayMode::MemGraph,
        TrayMode::TempGraph,
        TrayMode::PowerGraph,
        TrayMode::GpuGraph,
        TrayMode::GpuLed,
    ];

    /// The stable name saved in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            TrayMode::CpuGraph => "cpu-graph",
            TrayMode::CpuLed => "cpu-led",
            TrayMode::CoreLeds => "core-leds",
            TrayMode::MemGraph => "mem-graph",
            TrayMode::TempGraph => "temp-graph",
            TrayMode::PowerGraph => "power-graph",
            TrayMode::GpuGraph => "gpu-graph",
            TrayMode::GpuLed => "gpu-led",
        }
    }

    pub fn from_id(id: &str) -> Option<TrayMode> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    /// The menu text.
    pub fn label(self) -> &'static str {
        match self {
            TrayMode::CpuGraph => "CPU History Graph",
            TrayMode::CpuLed => "CPU LED Bar",
            TrayMode::CoreLeds => "Individual CPU LED Bars",
            TrayMode::MemGraph => "Memory History Graph",
            TrayMode::TempGraph => "Temperature History Graph",
            TrayMode::PowerGraph => "Power History Graph",
            TrayMode::GpuGraph => "GPU History Graph",
            TrayMode::GpuLed => "GPU LED Bar",
        }
    }
}

/// Recent values of every metric the icon can show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrayData {
    /// Percent, 0 to 100, oldest first.
    pub cpu: Vec<f32>,
    /// Each logical CPU now, percent.
    pub cores: Vec<f32>,
    /// Memory in use, percent.
    pub mem: Vec<f32>,
    /// Hottest sensor, °C (0 while there is no reading).
    pub temp: Vec<f32>,
    /// Watts.
    pub power: Vec<f32>,
    /// Percent.
    pub gpu: Vec<f32>,
    /// Whether this machine has each sensor (seen at least once).
    pub has_temp: bool,
    pub has_power: bool,
    pub has_gpu: bool,
}

impl TrayData {
    /// Whether the machine can supply what `mode` shows.
    pub fn available(&self, mode: TrayMode) -> bool {
        match mode {
            TrayMode::CpuGraph | TrayMode::CpuLed | TrayMode::MemGraph => true,
            TrayMode::CoreLeds => !self.cores.is_empty(),
            TrayMode::TempGraph => self.has_temp,
            TrayMode::PowerGraph => self.has_power,
            TrayMode::GpuGraph | TrayMode::GpuLed => self.has_gpu,
        }
    }

    /// The modes to offer, in menu order.
    pub fn modes(&self) -> Vec<TrayMode> {
        TrayMode::ALL
            .into_iter()
            .filter(|&m| self.available(m))
            .collect()
    }

    /// `wanted` when it can be shown here, else the CPU graph.
    pub fn usable(&self, wanted: TrayMode) -> TrayMode {
        if self.available(wanted) {
            wanted
        } else {
            TrayMode::CpuGraph
        }
    }
}

/// Collects [`TrayData`] from successive snapshots.
pub struct TrayFeed {
    cpu: History,
    mem: History,
    temp: History,
    power: History,
    gpu: History,
    cores: Vec<f32>,
    has_temp: bool,
    has_power: bool,
    has_gpu: bool,
}

impl Default for TrayFeed {
    fn default() -> Self {
        let h = || History::new(HISTORY_LEN);
        Self {
            cpu: h(),
            mem: h(),
            temp: h(),
            power: h(),
            gpu: h(),
            cores: Vec::new(),
            has_temp: false,
            has_power: false,
            has_gpu: false,
        }
    }
}

impl TrayFeed {
    pub fn push(&mut self, s: &Snapshot) {
        self.cpu.push(s.cpu_percent);
        self.mem.push(s.mem_fraction() * 100.0);
        self.temp.push(s.temperature_c.unwrap_or(0.0));
        self.power.push(s.power_watts.unwrap_or(0.0));
        self.gpu.push(s.gpu_percent.unwrap_or(0.0));
        self.cores = s.cpu_cores.clone();
        self.has_temp |= s.temperature_c.is_some();
        self.has_power |= s.power_watts.is_some();
        self.has_gpu |= s.gpu_percent.is_some();
    }

    pub fn data(&self) -> TrayData {
        TrayData {
            cpu: self.cpu.to_vec(),
            cores: self.cores.clone(),
            mem: self.mem.to_vec(),
            temp: self.temp.to_vec(),
            power: self.power.to_vec(),
            gpu: self.gpu.to_vec(),
            has_temp: self.has_temp,
            has_power: self.has_power,
            has_gpu: self.has_gpu,
        }
    }
}

/// How to draw: pixel size and the foreground for the bar behind it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub width: usize,
    pub height: usize,
    /// The menu bar / tray is dark (draw light marks) or light (dark marks).
    pub dark_bar: bool,
}

/// A finished picture: `rgba.len() == width * height * 4`, row 0 on top,
/// not premultiplied.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

type Rgba = [u8; 4];

/// LED rows in a bar.
const LED_ROWS: usize = 8;
/// A graph's baseline and an unlit LED are the foreground at this alpha.
const DIM_ALPHA: u8 = 70;

impl Style {
    fn fg(&self, alpha: u8) -> Rgba {
        if self.dark_bar {
            [255, 255, 255, alpha]
        } else {
            [20, 20, 20, alpha]
        }
    }
}

fn accent(mode: TrayMode, dark_bar: bool) -> [u8; 3] {
    let c = match mode {
        TrayMode::CpuGraph => [64, 156, 255],
        TrayMode::MemGraph => [176, 110, 255],
        TrayMode::TempGraph => [255, 140, 50],
        TrayMode::PowerGraph => [240, 200, 40],
        _ => [60, 200, 100],
    };
    if dark_bar {
        c
    } else {
        // A little darker so it stands out on a light bar.
        c.map(|v| (v as u16 * 4 / 5) as u8)
    }
}

/// An LED row's colour: green, then yellow, then red toward the top.
fn led_color(row: usize) -> [u8; 3] {
    let f = (row + 1) as f32 / LED_ROWS as f32;
    if f <= 0.6 {
        [60, 200, 90]
    } else if f <= 0.85 {
        [240, 200, 40]
    } else {
        [235, 70, 60]
    }
}

struct Canvas {
    w: usize,
    h: usize,
    px: Vec<u8>,
}

impl Canvas {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![0; w * h * 4],
        }
    }

    fn put(&mut self, x: usize, y: usize, c: Rgba) {
        if x < self.w && y < self.h {
            let i = (y * self.w + x) * 4;
            self.px[i..i + 4].copy_from_slice(&c);
        }
    }

    fn rect(&mut self, x0: usize, x1: usize, y0: usize, y1: usize, c: Rgba) {
        for y in y0..y1.min(self.h) {
            for x in x0..x1.min(self.w) {
                self.put(x, y, c);
            }
        }
    }
}

/// Draw `data` the way `mode` says. A mode with no data draws an empty frame.
pub fn render(mode: TrayMode, data: &TrayData, style: &Style) -> Icon {
    let (w, h) = (style.width.max(4), style.height.max(4));
    let mut cv = Canvas::new(w, h);
    match mode {
        TrayMode::CpuGraph => graph(&mut cv, style, mode, &data.cpu, 100.0),
        TrayMode::MemGraph => graph(&mut cv, style, mode, &data.mem, 100.0),
        TrayMode::TempGraph => graph(&mut cv, style, mode, &data.temp, TEMP_MAX_C),
        TrayMode::PowerGraph => {
            let peak = data.power.iter().copied().fold(1.0, f32::max);
            graph(&mut cv, style, mode, &data.power, nice_ceiling(peak));
        }
        TrayMode::GpuGraph => graph(&mut cv, style, mode, &data.gpu, 100.0),
        TrayMode::CpuLed => led_bar(&mut cv, style, data.cpu.last().copied()),
        TrayMode::GpuLed => led_bar(&mut cv, style, data.gpu.last().copied()),
        TrayMode::CoreLeds => core_leds(&mut cv, style, &data.cores),
    }
    Icon {
        width: w,
        height: h,
        rgba: cv.px,
    }
}

/// A history graph: the newest value at the right edge, the oldest at the
/// left once the series is full; a short series starts part way in.
fn graph(cv: &mut Canvas, style: &Style, mode: TrayMode, values: &[f32], max: f32) {
    let (w, h) = (cv.w, cv.h);
    let base_y = h - 1;
    cv.rect(0, w, base_y, h, style.fg(DIM_ALPHA));
    if values.is_empty() || max.is_nan() || max <= 0.0 {
        return;
    }
    let [r, g, b] = accent(mode, style.dark_bar);
    let plot_h = h - 1;
    let n = values.len();
    let top_of = |v: f32| {
        let f = (v / max).clamp(0.0, 1.0);
        plot_h - (f * (plot_h - 1) as f32).round() as usize - 1
    };
    let mut prev_top: Option<usize> = None;
    for x in 0..w {
        // Position in a full-length series, then in what we have.
        let p = x as f32 / (w - 1) as f32 * (HISTORY_LEN - 1) as f32 - (HISTORY_LEN - n) as f32;
        if p < 0.0 {
            continue;
        }
        let i0 = (p.floor() as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        let t = p - i0 as f32;
        let v = values[i0] * (1.0 - t) + values[i1] * t;
        let top = top_of(v);
        cv.rect(x, x + 1, top, plot_h, [r, g, b, 110]);
        // Join this column's line to the previous one so steep edges stay connected.
        let (lo, hi) = match prev_top {
            Some(pt) => (top.min(pt), top.max(pt)),
            None => (top, top),
        };
        cv.rect(x, x + 1, lo, hi + 1, [r, g, b, 255]);
        prev_top = Some(top);
    }
}

/// One column of LED segments filling from the bottom, `frac` 0 to 1.
fn led_column(cv: &mut Canvas, style: &Style, x0: usize, x1: usize, frac: f32) {
    let h = cv.h;
    let lit = (frac.clamp(0.0, 1.0) * LED_ROWS as f32).round() as usize;
    for row in 0..LED_ROWS {
        let y1 = h - row * h / LED_ROWS;
        let y0 = h - (row + 1) * h / LED_ROWS;
        // A one-pixel gap between segments when they are tall enough.
        let y0 = if y1 - y0 >= 3 { y0 + 1 } else { y0 };
        let c = if row < lit {
            let [r, g, b] = led_color(row);
            [r, g, b, 255]
        } else {
            style.fg(DIM_ALPHA)
        };
        cv.rect(x0, x1, y0, y1, c);
    }
}

/// A single LED bar for a percentage (nothing lit without a reading).
fn led_bar(cv: &mut Canvas, style: &Style, percent: Option<f32>) {
    let m = if cv.w > 8 { 1 } else { 0 };
    led_column(cv, style, m, cv.w - m, percent.unwrap_or(0.0) / 100.0);
}

/// One LED column per core. More cores than fit (two pixels each) are
/// averaged in groups.
fn core_leds(cv: &mut Canvas, style: &Style, cores: &[f32]) {
    if cores.is_empty() {
        return;
    }
    let cols = cores.len().min(cv.w / 2).max(1);
    let gap = usize::from(cv.w >= cols * 3);
    let col_w = (cv.w - (cols - 1) * gap) / cols;
    let used = cols * col_w + (cols - 1) * gap;
    let left = (cv.w - used) / 2;
    for c in 0..cols {
        let a = c * cores.len() / cols;
        let b = ((c + 1) * cores.len() / cols).max(a + 1);
        let avg = cores[a..b].iter().sum::<f32>() / (b - a) as f32;
        let x0 = left + c * (col_w + gap);
        led_column(cv, style, x0, x0 + col_w, avg / 100.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK: Style = Style {
        width: 32,
        height: 32,
        dark_bar: true,
    };
    const LIGHT: Style = Style {
        dark_bar: false,
        ..DARK
    };

    fn px(icon: &Icon, x: usize, y: usize) -> [u8; 4] {
        let i = (y * icon.width + x) * 4;
        icon.rgba[i..i + 4].try_into().unwrap()
    }

    fn opaque(icon: &Icon) -> usize {
        icon.rgba.chunks(4).filter(|p| p[3] == 255).count()
    }

    fn data() -> TrayData {
        TrayData {
            cpu: vec![10.0, 50.0, 90.0],
            cores: vec![0.0, 100.0, 50.0, 25.0],
            mem: vec![40.0; 5],
            temp: vec![55.0; 5],
            power: vec![8.0, 12.0],
            gpu: vec![30.0],
            has_temp: true,
            has_power: true,
            has_gpu: true,
        }
    }

    #[test]
    fn every_mode_gives_a_full_size_rgba_buffer() {
        for mode in TrayMode::ALL {
            for (w, h) in [(32, 32), (54, 36), (16, 16)] {
                let s = Style {
                    width: w,
                    height: h,
                    dark_bar: true,
                };
                let icon = render(mode, &data(), &s);
                assert_eq!((icon.width, icon.height), (w, h), "{mode:?}");
                assert_eq!(icon.rgba.len(), w * h * 4, "{mode:?}");
                assert!(icon.rgba.chunks(4).any(|p| p[3] > 0), "{mode:?} is blank");
            }
        }
    }

    #[test]
    fn rendering_is_deterministic_and_handles_no_data() {
        let d = data();
        assert_eq!(
            render(TrayMode::CpuGraph, &d, &DARK),
            render(TrayMode::CpuGraph, &d, &DARK)
        );
        for mode in TrayMode::ALL {
            let icon = render(mode, &TrayData::default(), &DARK);
            assert_eq!(icon.rgba.len(), 32 * 32 * 4, "{mode:?}");
            assert_eq!(opaque(&icon), 0, "nothing to draw for {mode:?}");
        }
    }

    #[test]
    fn a_taller_graph_value_draws_a_higher_line() {
        let d = |v: f32| TrayData {
            cpu: vec![v; HISTORY_LEN],
            ..Default::default()
        };
        let top_row = |icon: &Icon| {
            (0..icon.height)
                .find(|&y| px(icon, icon.width - 1, y)[3] == 255)
                .unwrap()
        };
        let low = top_row(&render(TrayMode::CpuGraph, &d(10.0), &DARK));
        let high = top_row(&render(TrayMode::CpuGraph, &d(90.0), &DARK));
        assert!(high < low, "90% ({high}) is above 10% ({low})");
        // 100% reaches the top row; 0% sits just above the baseline.
        assert_eq!(top_row(&render(TrayMode::CpuGraph, &d(100.0), &DARK)), 0);
        assert_eq!(top_row(&render(TrayMode::CpuGraph, &d(0.0), &DARK)), 30);
    }

    #[test]
    fn a_short_history_grows_in_from_the_right() {
        let d = TrayData {
            cpu: vec![50.0, 50.0],
            ..Default::default()
        };
        let icon = render(TrayMode::CpuGraph, &d, &DARK);
        assert_eq!(px(&icon, 0, 15)[3], 0, "left side still empty");
        assert_eq!(px(&icon, 31, 30)[3], 110, "right edge filled");
    }

    #[test]
    fn graphs_clamp_values_that_are_out_of_range() {
        let d = TrayData {
            cpu: vec![-50.0, 500.0, f32::NAN],
            ..Default::default()
        };
        let icon = render(TrayMode::CpuGraph, &d, &DARK);
        assert_eq!(icon.rgba.len(), 32 * 32 * 4);
    }

    #[test]
    fn the_power_graph_scales_to_its_peak() {
        let d = |w: f32| TrayData {
            power: vec![w; HISTORY_LEN],
            ..Default::default()
        };
        // 8 W alone fills the scale; the same value next to a 100 W peak does not.
        let mut with_peak = d(8.0);
        with_peak.power[0] = 100.0;
        let top = |t: &TrayData| {
            let i = render(TrayMode::PowerGraph, t, &DARK);
            (0..32).find(|&y| px(&i, 31, y)[3] == 255).unwrap()
        };
        assert!(top(&d(8.0)) < top(&with_peak));
    }

    #[test]
    fn the_led_bar_lights_segments_from_the_bottom() {
        let lit = |p: f32| {
            let d = TrayData {
                cpu: vec![p],
                ..Default::default()
            };
            let icon = render(TrayMode::CpuLed, &d, &DARK);
            (0..LED_ROWS)
                .filter(|&row| px(&icon, 16, 32 - row * 4 - 2)[3] == 255)
                .count()
        };
        assert_eq!(lit(0.0), 0);
        assert_eq!(lit(50.0), 4);
        assert_eq!(lit(100.0), 8);
        assert_eq!(lit(250.0), 8, "clamped");
    }

    #[test]
    fn led_colors_run_green_yellow_red() {
        let d = TrayData {
            cpu: vec![100.0],
            ..Default::default()
        };
        let icon = render(TrayMode::CpuLed, &d, &DARK);
        let color = |row: usize| px(&icon, 16, 32 - row * 4 - 2);
        assert_eq!(color(0), [60, 200, 90, 255]);
        assert_eq!(color(5), [240, 200, 40, 255]);
        assert_eq!(color(7), [235, 70, 60, 255]);
    }

    #[test]
    fn each_core_gets_its_own_column() {
        let icon = render(TrayMode::CoreLeds, &data(), &DARK);
        // 4 cores on 32 px: 7 px columns and a 1 px gap, centred.
        let col_x = |c: usize| c * 8 + 3;
        let lit = |c: usize| {
            (0..LED_ROWS)
                .filter(|&row| px(&icon, col_x(c), 32 - row * 4 - 2)[3] == 255)
                .count()
        };
        assert_eq!([lit(0), lit(1), lit(2), lit(3)], [0, 8, 4, 2]);
    }

    #[test]
    fn many_cores_are_averaged_into_the_columns_that_fit() {
        let s = Style { width: 16, ..DARK };
        let mut cores = vec![100.0; 32];
        cores.extend(vec![0.0; 32]);
        let icon = render(
            TrayMode::CoreLeds,
            &TrayData {
                cores,
                ..Default::default()
            },
            &s,
        );
        // 8 columns of 2 px: the left half full, the right half empty.
        assert_eq!(px(&icon, 0, 30)[3], 255);
        assert_eq!(px(&icon, 15, 30)[3], 70);
    }

    #[test]
    fn the_foreground_follows_the_bar_brightness() {
        let d = data();
        let dark = render(TrayMode::CpuGraph, &d, &DARK);
        let light = render(TrayMode::CpuGraph, &d, &LIGHT);
        assert_eq!(px(&dark, 5, 31), [255, 255, 255, DIM_ALPHA]);
        assert_eq!(px(&light, 5, 31), [20, 20, 20, DIM_ALPHA]);
    }

    #[test]
    fn modes_without_a_sensor_are_hidden_and_fall_back_to_the_cpu_graph() {
        let mut d = data();
        assert_eq!(d.modes().len(), 8);
        d.has_gpu = false;
        d.has_temp = false;
        d.has_power = false;
        d.cores.clear();
        assert_eq!(
            d.modes(),
            [TrayMode::CpuGraph, TrayMode::CpuLed, TrayMode::MemGraph]
        );
        assert_eq!(d.usable(TrayMode::GpuLed), TrayMode::CpuGraph);
        assert_eq!(d.usable(TrayMode::MemGraph), TrayMode::MemGraph);
    }

    #[test]
    fn mode_ids_round_trip() {
        for m in TrayMode::ALL {
            assert_eq!(TrayMode::from_id(m.id()), Some(m));
        }
        assert_eq!(TrayMode::from_id("nope"), None);
    }

    #[test]
    fn the_feed_notices_which_sensors_exist() {
        let mut feed = TrayFeed::default();
        let mut s = Snapshot {
            cpu_percent: 20.0,
            mem_total: 100,
            mem_used: 25,
            cpu_cores: vec![1.0, 2.0],
            ..Default::default()
        };
        feed.push(&s);
        assert!(!feed.data().has_gpu && !feed.data().has_temp);
        s.gpu_percent = Some(60.0);
        feed.push(&s);
        s.gpu_percent = None;
        feed.push(&s);
        let d = feed.data();
        assert!(d.has_gpu, "stays on once seen");
        assert_eq!(d.cpu, [20.0; 3]);
        assert_eq!(d.mem, [25.0; 3]);
        assert_eq!(d.gpu, [0.0, 60.0, 0.0]);
        assert_eq!(d.cores, [1.0, 2.0]);
    }
}
