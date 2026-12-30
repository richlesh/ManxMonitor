//! Windows readings for the Performance page, without admin rights:
//!
//! * GPU engines: the `\GPU Engine(*)\Utilization Percentage` performance
//!   counters, which Task Manager uses. Each counter instance is one engine
//!   of one adapter as used by one process, for example
//!   `pid_1234_luid_0x00000000_0x0000D1B9_phys_0_eng_3_engtype_3D`. The
//!   processes are added up per engine, and each graph has one line per
//!   engine of its type, on every GPU.
//! * NPUs: the adapters DXCore reports as NPUs. Their engines appear in the
//!   same counters, under the NPU's LUID.
//!
//! * Temperature: the ACPI thermal zones' `\Thermal Zone Information(*)`
//!   counters (sysinfo reads temperatures through WMI, which needs admin).
//! * Power: the battery's discharge rate (`CallNtPowerInformation`) while on
//!   battery, else an ACPI power meter's `\Power Meter(*)\Power` counter.
//!
//! Windows GPUs have no tiler engine, so it is always "n/a". Some AMD GPUs
//! report one "Video Codec" engine for both encoding and decoding; it is
//! shown on both graphs.

// Off Windows only the parsers are built, for their tests.
#![cfg_attr(not(target_os = "windows"), allow(dead_code, unused_imports))]

use std::collections::HashMap;

use crate::accel::{npu_name, present, record, Engines, Reading, Unit};

/// The parts of a `GPU Engine` instance name used here.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Instance {
    /// The adapter, as `0xHHHHHHHH_0xLLLLLLLL` in lower case.
    luid: String,
    /// The engine within the adapter (`phys_N_eng_M`).
    engine: String,
    /// The engine type without spaces, in lower case (`3d`, `videodecode`).
    kind: String,
}

fn parse_instance(name: &str) -> Option<Instance> {
    let rest = &name[name.find("luid_")? + 5..];
    let (luid, rest) = rest.split_once("_phys_")?;
    let (engine, kind) = rest.split_once("_engtype_")?;
    Some(Instance {
        luid: luid.to_ascii_lowercase(),
        engine: engine.to_string(),
        kind: kind.replace(' ', "").to_ascii_lowercase(),
    })
}

/// Per engine (adapter, engine, type): every process's share added up.
type Busy = HashMap<(String, String, String), f32>;

fn per_engine(values: &[(String, f64)]) -> Busy {
    let mut engines: HashMap<(String, String, String), f64> = HashMap::new();
    for (name, v) in values {
        if let Some(i) = parse_instance(name) {
            *engines.entry((i.luid, i.engine, i.kind)).or_default() += v.max(0.0);
        }
    }
    engines
        .into_iter()
        .map(|(k, v)| (k, v.min(100.0) as f32))
        .collect()
}

/// The GPU graphs, one line per engine, from every adapter that is not an
/// NPU (`npus` are the NPUs' LUIDs).
fn gpu_engines(busy: &Busy, npus: &[String]) -> Engines {
    let mut e = Engines::default();
    let pc = Unit::Percent;
    for ((luid, engine, kind), &p) in busy {
        if npus.contains(luid) {
            continue;
        }
        let key = format!("{luid}/{engine}");
        let p = Some(p);
        match kind.as_str() {
            "3d" => record(&mut e.renderer, pc, &key, p),
            "videoencode" => record(&mut e.encoder, pc, &key, p),
            "videodecode" => record(&mut e.decoder, pc, &key, p),
            "videocodec" => {
                record(&mut e.encoder, pc, &key, p);
                record(&mut e.decoder, pc, &key, p);
            }
            "videoprocessing" => record(&mut e.scaler, pc, &key, p),
            _ => {}
        }
    }
    e
}

/// The busiest engine of one NPU.
fn npu_percent(busy: &Busy, luid: &str) -> f32 {
    busy.iter()
        .filter(|((l, _, _), _)| l == luid)
        .map(|(_, &p)| p)
        .fold(0.0, f32::max)
}

#[cfg(target_os = "windows")]
mod os {
    use windows::core::{w, GUID, PCWSTR};
    use windows::Win32::Foundation::LUID;
    use windows::Win32::Graphics::DXCore::{
        DXCoreCreateAdapterFactory, DriverDescription, IDXCoreAdapter, IDXCoreAdapterFactory,
        IDXCoreAdapterList, InstanceLuid, DXCORE_ADAPTER_ATTRIBUTE_D3D12_CORE_COMPUTE,
        DXCORE_ADAPTER_ATTRIBUTE_D3D12_GRAPHICS,
    };
    use windows::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
        PDH_MORE_DATA,
    };

    /// `DXCORE_HARDWARE_TYPE_ATTRIBUTE_NPU` (Windows 11 24H2 SDK; not in
    /// the `windows` crate yet).
    const HARDWARE_TYPE_NPU: GUID = GUID::from_u128(0xd46140c4_add7_451b_9e56_06fe8c3b58ed);
    /// `DXCORE_ADAPTER_ATTRIBUTE_D3D12_GENERIC_ML`.
    const GENERIC_ML: GUID = GUID::from_u128(0xb71b0d41_1088_422f_a27c_0250b7d3a988);

    /// A PDH query on one counter of every instance, such as
    /// `\GPU Engine(*)\Utilization Percentage`.
    pub struct Counters {
        query: PDH_HQUERY,
        counter: PDH_HCOUNTER,
    }

    // The handles are only used from the sampling thread that owns them.
    unsafe impl Send for Counters {}

    impl Counters {
        pub fn gpu() -> Option<Self> {
            Self::open(w!("\\GPU Engine(*)\\Utilization Percentage"))
        }

        /// `None` when the counter doesn't exist on this machine.
        pub fn open(path: PCWSTR) -> Option<Self> {
            unsafe {
                let mut query = PDH_HQUERY::default();
                if PdhOpenQueryW(None, 0, &mut query) != 0 {
                    return None;
                }
                let mut counter = PDH_HCOUNTER::default();
                if PdhAddEnglishCounterW(query, path, 0, &mut counter) != 0 {
                    PdhCloseQuery(query);
                    return None;
                }
                // Rates need two collections; this is the first.
                PdhCollectQueryData(query);
                Some(Self { query, counter })
            }
        }

        /// Every instance and its percentage since the previous call.
        pub fn read(&mut self) -> Option<Vec<(String, f64)>> {
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return None;
                }
                let (mut size, mut count) = (0u32, 0u32);
                let r = PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut count,
                    None,
                );
                if r != PDH_MORE_DATA {
                    // No instances at all (no process is using a GPU).
                    return Some(Vec::new());
                }
                // PDH packs the item array and the names it points to into
                // one buffer, so allocate whole items to keep it aligned.
                let item = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> =
                    vec![Default::default(); (size as usize).div_ceil(item)];
                if PdhGetFormattedCounterArrayW(
                    self.counter,
                    PDH_FMT_DOUBLE,
                    &mut size,
                    &mut count,
                    Some(buf.as_mut_ptr()),
                ) != 0
                {
                    return None;
                }
                Some(
                    buf[..count as usize]
                        .iter()
                        .filter(|i| i.FmtValue.CStatus == 0)
                        .filter_map(|i| {
                            Some((i.szName.to_string().ok()?, i.FmtValue.Anonymous.doubleValue))
                        })
                        .collect(),
                )
            }
        }
    }

    impl Drop for Counters {
        fn drop(&mut self) {
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    /// The battery's draw in milliwatts while discharging, as
    /// (present, discharging, rate); the rate is negative when discharging.
    pub fn battery() -> Option<(bool, bool, i32)> {
        use windows::Win32::System::Power::{
            CallNtPowerInformation, SystemBatteryState, SYSTEM_BATTERY_STATE,
        };
        let mut state = SYSTEM_BATTERY_STATE::default();
        let status = unsafe {
            CallNtPowerInformation(
                SystemBatteryState,
                None,
                0,
                Some(&mut state as *mut _ as *mut _),
                std::mem::size_of::<SYSTEM_BATTERY_STATE>() as u32,
            )
        };
        if status.is_err() {
            return None;
        }
        Some((state.BatteryPresent, state.Discharging, state.Rate as i32))
    }

    /// The NPUs: their LUIDs (formatted like the counter names) and names.
    pub fn npus() -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let Ok(factory) = (unsafe { DXCoreCreateAdapterFactory::<IDXCoreAdapterFactory>() }) else {
            return out;
        };
        for filter in [
            HARDWARE_TYPE_NPU,
            GENERIC_ML,
            DXCORE_ADAPTER_ATTRIBUTE_D3D12_CORE_COMPUTE,
        ] {
            let Ok(list) = (unsafe { factory.CreateAdapterList::<IDXCoreAdapterList>(&[filter]) })
            else {
                continue;
            };
            for i in 0..unsafe { list.GetAdapterCount() } {
                let Ok(a) = (unsafe { list.GetAdapter::<IDXCoreAdapter>(i) }) else {
                    continue;
                };
                let is_npu = unsafe {
                    a.IsAttributeSupported(&HARDWARE_TYPE_NPU)
                        || (a.IsAttributeSupported(&GENERIC_ML)
                            && !a.IsAttributeSupported(&DXCORE_ADAPTER_ATTRIBUTE_D3D12_GRAPHICS))
                };
                if !is_npu {
                    continue;
                }
                let mut luid = LUID::default();
                let got = unsafe {
                    a.GetProperty(
                        InstanceLuid,
                        std::mem::size_of::<LUID>(),
                        &mut luid as *mut LUID as *mut _,
                    )
                };
                if got.is_err() {
                    continue;
                }
                let key = format!("0x{:08x}_0x{:08x}", luid.HighPart as u32, luid.LowPart);
                if out.iter().any(|(k, _)| *k == key) {
                    continue;
                }
                out.push((key, description(&a).unwrap_or_else(|| "NPU".into())));
            }
        }
        out
    }

    fn description(a: &IDXCoreAdapter) -> Option<String> {
        unsafe {
            let size = a.GetPropertySize(DriverDescription).ok()?;
            let mut buf = vec![0u8; size];
            a.GetProperty(DriverDescription, size, buf.as_mut_ptr() as *mut _)
                .ok()?;
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            let s = String::from_utf8_lossy(&buf[..end]).trim().to_string();
            (!s.is_empty()).then_some(s)
        }
    }
}

/// The Performance page's GPU engines and NPUs.
#[cfg(target_os = "windows")]
pub struct Accel {
    counters: Option<os::Counters>,
    /// LUID and name of each NPU.
    npus: Vec<(String, String)>,
}

#[cfg(target_os = "windows")]
impl Default for Accel {
    fn default() -> Self {
        Self {
            counters: os::Counters::gpu(),
            npus: os::npus(),
        }
    }
}

#[cfg(target_os = "windows")]
impl Accel {
    pub fn read(&mut self) -> (Engines, Vec<Reading>) {
        let values = self.counters.as_mut().and_then(os::Counters::read);
        let busy = values.as_deref().map(per_engine);
        let luids: Vec<String> = self.npus.iter().map(|(l, _)| l.clone()).collect();
        let mut e = busy
            .as_ref()
            .map(|b| gpu_engines(b, &luids))
            .unwrap_or_default();
        if busy.is_some() {
            // An engine no process is using is idle, not unknown.
            for slot in [
                &mut e.renderer,
                &mut e.encoder,
                &mut e.decoder,
                &mut e.scaler,
            ] {
                present(slot, Unit::Percent);
            }
        }
        let count = self.npus.len();
        let npus = self
            .npus
            .iter()
            .enumerate()
            .map(|(i, (luid, name))| Reading {
                name: if count > 1 {
                    npu_name(name, i, count)
                } else {
                    name.clone()
                },
                unit: Unit::Percent,
                value: busy.as_ref().map(|b| npu_percent(b, luid)),
                lines: Vec::new(),
            })
            .collect();
        (e, npus)
    }
}

/// The hottest ACPI thermal zone in °C, from `High Precision Temperature`
/// (tenths of a kelvin) or `Temperature` (kelvin) counter values.
fn thermal_celsius(values: &[(String, f64)], tenths: bool) -> Option<f32> {
    let k = if tenths { 10.0 } else { 1.0 };
    crate::sampler::hottest(values.iter().map(|(_, v)| (v / k - 273.15) as f32))
}

/// The battery's draw in watts while it runs the machine.
fn battery_watts(present: bool, discharging: bool, rate_mw: i32) -> Option<f32> {
    (present && discharging && rate_mw != 0).then(|| rate_mw.unsigned_abs() as f32 / 1000.0)
}

/// The power meters' total in watts (`\Power Meter(*)\Power`, milliwatts),
/// without the `_Total` instance.
fn meter_watts(values: &[(String, f64)]) -> Option<f32> {
    let meters: Vec<f64> = values
        .iter()
        .filter(|(n, v)| n != "_Total" && v.is_finite() && *v > 0.0)
        .map(|(_, v)| *v)
        .collect();
    (!meters.is_empty()).then(|| (meters.iter().sum::<f64>() / 1000.0) as f32)
}

/// What each reading source answered, for the diagnostic report.
#[cfg(target_os = "windows")]
pub fn diagnostics() -> Vec<(String, String)> {
    use windows::core::w;
    let mut out = Vec::new();
    let list = |v: Vec<String>| {
        if v.is_empty() {
            "none".to_string()
        } else {
            v.join(", ")
        }
    };
    match os::Counters::gpu().as_mut().and_then(os::Counters::read) {
        None => out.push(("PDH GPU Engine counters".into(), "not available".into())),
        Some(values) => {
            let mut kinds: Vec<String> = values
                .iter()
                .filter_map(|(n, _)| parse_instance(n).map(|i| i.kind))
                .collect();
            kinds.sort();
            kinds.dedup();
            let mut luids: Vec<String> = values
                .iter()
                .filter_map(|(n, _)| parse_instance(n).map(|i| i.luid))
                .collect();
            luids.sort();
            luids.dedup();
            out.push((
                "PDH GPU Engine counters".into(),
                format!("{} instances", values.len()),
            ));
            out.push(("  engine types".into(), list(kinds)));
            out.push(("  adapters (LUID)".into(), list(luids)));
        }
    }
    let npus: Vec<String> = os::npus()
        .into_iter()
        .map(|(luid, name)| format!("{name} ({luid})"))
        .collect();
    out.push(("DXCore NPUs".into(), list(npus)));
    for (label, path) in [
        (
            "PDH Thermal Zone High Precision Temperature",
            w!("\\Thermal Zone Information(*)\\High Precision Temperature"),
        ),
        (
            "PDH Thermal Zone Temperature",
            w!("\\Thermal Zone Information(*)\\Temperature"),
        ),
        ("PDH Power Meter", w!("\\Power Meter(*)\\Power")),
    ] {
        let v = match os::Counters::open(path) {
            None => "not available".into(),
            Some(mut c) => {
                std::thread::sleep(std::time::Duration::from_millis(200));
                list(
                    c.read()
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(n, v)| format!("{n} = {v:.1}"))
                        .collect(),
                )
            }
        };
        out.push((label.into(), v));
    }
    out.push((
        "Battery (CallNtPowerInformation)".into(),
        match os::battery() {
            None => "not available".into(),
            Some((present, discharging, rate)) => {
                format!("present {present}, discharging {discharging}, rate {rate} mW")
            }
        },
    ));
    out
}

/// Temperature and power, read without admin rights.
#[cfg(target_os = "windows")]
pub struct Sensors {
    /// The thermal zone counter, and whether it is in tenths of a kelvin.
    thermal: Option<(os::Counters, bool)>,
    meter: Option<os::Counters>,
}

#[cfg(target_os = "windows")]
impl Default for Sensors {
    fn default() -> Self {
        use windows::core::w;
        let thermal = os::Counters::open(w!(
            "\\Thermal Zone Information(*)\\High Precision Temperature"
        ))
        .map(|c| (c, true))
        .or_else(|| {
            os::Counters::open(w!("\\Thermal Zone Information(*)\\Temperature")).map(|c| (c, false))
        });
        Self {
            thermal,
            meter: os::Counters::open(w!("\\Power Meter(*)\\Power")),
        }
    }
}

#[cfg(target_os = "windows")]
impl Sensors {
    pub fn temperature_c(&mut self) -> Option<f32> {
        let (c, tenths) = self.thermal.as_mut()?;
        let tenths = *tenths;
        thermal_celsius(&c.read()?, tenths)
    }

    pub fn power_watts(&mut self) -> Option<f32> {
        if let Some(w) = os::battery().and_then(|(p, d, r)| battery_watts(p, d, r)) {
            return Some(w);
        }
        meter_watts(&self.meter.as_mut()?.read()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(name: &str, p: f64) -> (String, f64) {
        (name.to_string(), p)
    }

    #[test]
    fn thermal_zones_become_celsius() {
        let z = |v| ("\\_TZ.TZ00".to_string(), v);
        // 318.15 K is 45 °C; the hottest zone wins.
        assert_eq!(thermal_celsius(&[z(3181.5), z(3031.5)], true), Some(45.0));
        assert_eq!(thermal_celsius(&[z(318.15)], false), Some(45.0));
        assert_eq!(thermal_celsius(&[z(0.0)], false), None, "not a reading");
        assert_eq!(thermal_celsius(&[], true), None);
    }

    #[test]
    fn the_battery_and_power_meters_give_watts() {
        assert_eq!(battery_watts(true, true, -12_500), Some(12.5));
        assert_eq!(battery_watts(true, false, 8_000), None, "charging");
        assert_eq!(battery_watts(false, true, -1), None, "no battery");
        let m = |n: &str, v| (n.to_string(), v);
        assert_eq!(
            meter_watts(&[m("Power Meter (0)", 30_000.0), m("_Total", 30_000.0)]),
            Some(30.0)
        );
        assert_eq!(meter_watts(&[m("Power Meter (0)", 0.0)]), None);
    }

    #[test]
    fn instance_names_parse() {
        let i =
            parse_instance("pid_1234_luid_0x00000000_0x0000D1B9_phys_0_eng_3_engtype_3D").unwrap();
        assert_eq!(i.luid, "0x00000000_0x0000d1b9");
        assert_eq!(i.engine, "0_eng_3");
        assert_eq!(i.kind, "3d");
        let c = parse_instance("pid_8_luid_0x0_0x1_phys_0_eng_5_engtype_Video Codec").unwrap();
        assert_eq!(c.kind, "videocodec");
        assert_eq!(parse_instance("_Total"), None);
    }

    #[test]
    fn processes_add_up_and_each_engine_gets_a_line() {
        let busy = per_engine(&[
            v("pid_1_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 30.0),
            v("pid_2_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 25.0),
            v("pid_2_luid_0x0_0xA_phys_0_eng_1_engtype_3D", 70.0),
            v("pid_3_luid_0x0_0xA_phys_0_eng_7_engtype_VideoDecode", 12.5),
            v("pid_3_luid_0x0_0xB_phys_0_eng_0_engtype_3D", 90.0),
            v("pid_4_luid_0x0_0xC_phys_0_eng_0_engtype_Compute", 40.0),
        ]);
        let e = gpu_engines(&busy, &["0x0_0xc".into()]);
        let mut r = e.renderer.unwrap();
        r.lines.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            r.lines,
            [
                ("0x0_0xa/0_eng_0".into(), 55.0),
                ("0x0_0xa/0_eng_1".into(), 70.0),
                ("0x0_0xb/0_eng_0".into(), 90.0),
            ],
            "processes added per engine; one line per engine on every GPU"
        );
        assert_eq!(r.value(), 90.0);
        assert_eq!(e.decoder.unwrap().value(), 12.5);
        assert_eq!(e.tiler, None);
        assert_eq!(npu_percent(&busy, "0x0_0xc"), 40.0);
        assert_eq!(npu_percent(&busy, "0x0_0xd"), 0.0, "an idle NPU");
    }

    #[test]
    fn a_shared_video_codec_engine_shows_on_both_graphs() {
        let busy = per_engine(&[v(
            "pid_1_luid_0x0_0xA_phys_0_eng_2_engtype_Video Codec",
            20.0,
        )]);
        let e = gpu_engines(&busy, &[]);
        assert_eq!(e.encoder.unwrap().value(), 20.0);
        assert_eq!(e.decoder.unwrap().value(), 20.0);
    }
}
