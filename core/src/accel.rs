//! The GPU engines and NPUs shown on the Performance page.
//!
//! What can be measured differs by OS, so every reading carries its unit:
//! a busy percentage where the OS counts engine time (Linux, Windows, and on
//! macOS the renderer, tiler and video engines), and power in watts where
//! only energy is counted (the macOS media scaler and Neural Engine).

/// What a reading measures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Unit {
    /// Busy time, 0 to 100.
    #[default]
    Percent,
    /// Power draw in watts.
    Watts,
}

/// One graph's value at one moment, or `None` when it can't be read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub name: String,
    pub unit: Unit,
    /// The busiest of `lines` (or the only value).
    pub value: Option<f32>,
    /// One value per engine where the OS reports engines of this type
    /// separately (several encoders, several GPUs), keyed by a name that
    /// stays the same between readings. Sorted by key.
    pub lines: Vec<(String, f32)>,
}

/// The GPU engines, in the order the page shows them.
pub const GPU_ENGINES: [&str; 5] = [
    "Renderer",
    "Tiler",
    "Video Encoder",
    "Video Decoder",
    "Media Scaler",
];

/// One type of GPU engine: its unit and a value for each engine of that type.
#[derive(Debug, Clone, PartialEq)]
pub struct Engine {
    pub unit: Unit,
    /// Keyed by engine; empty when the engine exists but no engine reported
    /// yet (it reads 0).
    pub lines: Vec<(String, f32)>,
}

impl Engine {
    /// The busiest engine of this type.
    pub fn value(&self) -> f32 {
        self.lines.iter().map(|l| l.1).fold(0.0, f32::max)
    }
}

/// Note that this OS has an engine type, at 0 until one of its engines reports.
pub fn present(slot: &mut Option<Engine>, unit: Unit) {
    slot.get_or_insert_with(|| Engine {
        unit,
        lines: Vec::new(),
    });
}

/// Record `value` for the engine `key`; if it is recorded twice (two
/// sources for one engine), the larger value is kept. Percentages are
/// clamped to 0–100 and bad values ignored.
pub fn record(slot: &mut Option<Engine>, unit: Unit, key: &str, value: Option<f32>) {
    let Some(v) = value.filter(|v| v.is_finite()) else {
        return;
    };
    let v = match unit {
        Unit::Percent => v.clamp(0.0, 100.0),
        Unit::Watts => v.max(0.0),
    };
    present(slot, unit);
    let lines = &mut slot.as_mut().expect("just set").lines;
    match lines.iter_mut().find(|(k, _)| k == key) {
        Some((_, x)) => *x = x.max(v),
        None => lines.push((key.to_string(), v)),
    }
}

/// The GPU engines as found by a platform reader, before naming.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Engines {
    /// Whole-GPU use, 0 to 100, where the OS reports it separately (macOS).
    pub device: Option<f32>,
    pub renderer: Option<Engine>,
    pub tiler: Option<Engine>,
    pub encoder: Option<Engine>,
    pub decoder: Option<Engine>,
    pub scaler: Option<Engine>,
}

impl Engines {
    /// The five engines as readings in [`GPU_ENGINES`] order. An engine that
    /// can't be read gets its unit from `units` (what this OS would report).
    pub fn readings(&self, units: [Unit; 5]) -> Vec<Reading> {
        [
            &self.renderer,
            &self.tiler,
            &self.encoder,
            &self.decoder,
            &self.scaler,
        ]
        .into_iter()
        .zip(GPU_ENGINES)
        .zip(units)
        .map(|((e, name), unit)| {
            let mut lines = e.as_ref().map(|e| e.lines.clone()).unwrap_or_default();
            lines.sort_by(|a, b| a.0.cmp(&b.0));
            Reading {
                name: name.to_string(),
                unit: e.as_ref().map_or(unit, |e| e.unit),
                value: e.as_ref().map(Engine::value),
                lines,
            }
        })
        .collect()
    }
}

/// What each GPU engine is measured in on this OS.
#[cfg(target_os = "macos")]
pub const UNITS: [Unit; 5] = [
    Unit::Percent,
    Unit::Percent,
    Unit::Percent,
    Unit::Percent,
    Unit::Watts,
];
/// What each GPU engine is measured in on this OS.
#[cfg(not(target_os = "macos"))]
pub const UNITS: [Unit; 5] = [Unit::Percent; 5];
/// What NPUs are measured in on this OS.
#[cfg(target_os = "macos")]
pub const NPU_UNIT: Unit = Unit::Watts;
/// What NPUs are measured in on this OS.
#[cfg(not(target_os = "macos"))]
pub const NPU_UNIT: Unit = Unit::Percent;

/// The NPU name for unit `index` of `count`: "NPU" alone, else "NPU 1", ….
pub fn npu_name(base: &str, index: usize, count: usize) -> String {
    if count <= 1 {
        base.to_string()
    } else {
        format!("{base} {}", index + 1)
    }
}

#[cfg(target_os = "linux")]
pub use crate::linux::Accel;
/// The platform reader for this OS, or one that finds nothing.
#[cfg(target_os = "macos")]
pub use crate::macos::Accel;
#[cfg(target_os = "windows")]
pub use crate::windows::Accel;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
#[derive(Default)]
pub struct Accel;

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
impl Accel {
    pub fn read(&mut self) -> (Engines, Vec<Reading>) {
        (Engines::default(), Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readings_come_in_page_order_with_their_units_and_lines() {
        let mut e = Engines::default();
        record(&mut e.renderer, Unit::Percent, "GPU 0", Some(40.0));
        record(&mut e.encoder, Unit::Watts, "AVE1", Some(0.25));
        record(&mut e.encoder, Unit::Watts, "AVE0", Some(0.5));
        present(&mut e.decoder, Unit::Percent);
        let r = e.readings([Unit::Watts; 5]);
        let names: Vec<&str> = r.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, GPU_ENGINES);
        assert_eq!(r[0].value, Some(40.0));
        assert_eq!(r[0].unit, Unit::Percent);
        assert_eq!(r[1].value, None);
        assert_eq!(
            r[1].unit,
            Unit::Watts,
            "a missing engine keeps the OS's unit"
        );
        assert_eq!(r[2].value, Some(0.5), "the busiest encoder");
        assert_eq!(
            r[2].lines,
            [("AVE0".into(), 0.5), ("AVE1".into(), 0.25)],
            "sorted"
        );
        assert_eq!(r[3].value, Some(0.0), "present but idle");
        assert!(r[3].lines.is_empty());
    }

    #[test]
    fn a_twice_recorded_engine_keeps_the_larger_value_and_values_are_clamped() {
        let mut slot = None;
        record(&mut slot, Unit::Percent, "a", Some(30.0));
        record(&mut slot, Unit::Percent, "a", Some(50.0));
        record(&mut slot, Unit::Percent, "a", Some(20.0));
        record(&mut slot, Unit::Percent, "b", Some(250.0));
        record(&mut slot, Unit::Percent, "c", Some(f32::NAN));
        record(&mut slot, Unit::Percent, "d", None);
        let e = slot.unwrap();
        assert_eq!(e.lines, [("a".into(), 50.0), ("b".into(), 100.0)]);
        assert_eq!(e.value(), 100.0);
    }

    #[test]
    fn a_single_npu_has_no_number() {
        assert_eq!(npu_name("NPU", 0, 1), "NPU");
        assert_eq!(npu_name("NPU", 1, 2), "NPU 2");
    }
}
