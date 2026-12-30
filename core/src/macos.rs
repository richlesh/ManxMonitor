//! macOS readings that `sysinfo` doesn't have: GPU use and system power.
//! Both come from IOKit and need no root.
//!
//! * GPU use: the `"Device Utilization %"` that each GPU driver
//!   (`IOAccelerator`) publishes in its `PerformanceStatistics`. With more
//!   than one GPU the busiest is reported.
//! * Power: on laptops, the battery controller's `PowerTelemetryData`
//!   (`SystemLoad`, or `SystemPowerIn` when that is missing), in milliwatts.
//!   Elsewhere the SMC key `PSTR` (total system power), which is not
//!   documented by Apple but is widely used.
//! * The Performance page: the renderer and tiler from the same
//!   `PerformanceStatistics`; how busy the video encoder and decoder are
//!   from IOReport's "SOC Floor" channels (the share of time each held the
//!   chip above its lowest voltage); and the power of the scaler and Neural
//!   Engine from IOReport's "Energy Model" channels.
//!   IOReport is a private framework, so it is loaded at run time and every
//!   reading becomes "n/a" if it is missing.

use std::ffi::{c_char, c_void};
use std::mem::size_of;
use std::time::Instant;

use core_foundation_sys::array::{
    CFArrayGetCount, CFArrayGetTypeID, CFArrayGetValueAtIndex, CFArrayRef,
};
use core_foundation_sys::dictionary::{CFDictionaryCreateMutableCopy, CFMutableDictionaryRef};
use core_foundation_sys::string::CFStringGetCString;

use crate::accel::{npu_name, record, Engines, Reading, Unit};

use core_foundation_sys::base::{
    kCFAllocatorDefault, CFAllocatorRef, CFGetTypeID, CFRelease, CFTypeRef,
};
use core_foundation_sys::dictionary::{
    CFDictionaryGetTypeID, CFDictionaryGetValue, CFDictionaryRef,
};
use core_foundation_sys::number::{
    kCFNumberSInt64Type, CFNumberGetTypeID, CFNumberGetValue, CFNumberRef,
};
use core_foundation_sys::string::{kCFStringEncodingUTF8, CFStringCreateWithBytes, CFStringRef};

type MachPort = u32;
type IoObject = MachPort;
type KernReturn = i32;

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(name: *const c_char) -> CFDictionaryRef;
    fn IOServiceGetMatchingServices(
        main_port: MachPort,
        matching: CFDictionaryRef,
        iter: *mut IoObject,
    ) -> KernReturn;
    fn IOIteratorNext(iter: IoObject) -> IoObject;
    fn IOObjectRelease(object: IoObject) -> KernReturn;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> CFTypeRef;
    fn IOServiceOpen(
        service: IoObject,
        owning_task: MachPort,
        kind: u32,
        connect: *mut IoObject,
    ) -> KernReturn;
    fn IOServiceClose(connect: IoObject) -> KernReturn;
    fn IOConnectCallStructMethod(
        connect: IoObject,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> KernReturn;
}

extern "C" {
    static mach_task_self_: MachPort;
}

/// The default main port.
const MAIN_PORT: MachPort = 0;

/// An IOKit object, released when dropped.
struct Object(IoObject);

impl Drop for Object {
    fn drop(&mut self) {
        unsafe { IOObjectRelease(self.0) };
    }
}

/// A Core Foundation object we own, released when dropped.
struct Cf(CFTypeRef);

impl Drop for Cf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

fn cf_string(s: &str) -> Option<Cf> {
    let r = unsafe {
        CFStringCreateWithBytes(
            kCFAllocatorDefault,
            s.as_ptr(),
            s.len() as _,
            kCFStringEncodingUTF8,
            0,
        )
    };
    (!r.is_null()).then(|| Cf(r as CFTypeRef))
}

/// Every IOKit service of a class.
/// `class` is NUL-terminated.
fn services(class: &[u8]) -> Vec<Object> {
    debug_assert!(class.ends_with(b"\0"));
    let mut out = Vec::new();
    unsafe {
        // IOServiceGetMatchingServices takes ownership of `matching`.
        let matching = IOServiceMatching(class.as_ptr() as *const c_char);
        if matching.is_null() {
            return out;
        }
        let mut iter = 0;
        if IOServiceGetMatchingServices(MAIN_PORT, matching, &mut iter) != 0 {
            return out;
        }
        let iter = Object(iter);
        loop {
            let s = IOIteratorNext(iter.0);
            if s == 0 {
                break;
            }
            out.push(Object(s));
        }
    }
    out
}

/// A property of a registry entry.
fn property(entry: &Object, key: &str) -> Option<Cf> {
    let key = cf_string(key)?;
    let r = unsafe {
        IORegistryEntryCreateCFProperty(entry.0, key.0 as CFStringRef, kCFAllocatorDefault, 0)
    };
    (!r.is_null()).then(|| Cf(r))
}

/// An integer in a dictionary-valued property.
fn dict_int(dict: &Cf, key: &str) -> Option<i64> {
    unsafe {
        if CFGetTypeID(dict.0) != CFDictionaryGetTypeID() {
            return None;
        }
        let key = cf_string(key)?;
        let v = CFDictionaryGetValue(dict.0 as CFDictionaryRef, key.0);
        if v.is_null() || CFGetTypeID(v) != CFNumberGetTypeID() {
            return None;
        }
        let mut n: i64 = 0;
        CFNumberGetValue(
            v as CFNumberRef,
            kCFNumberSInt64Type,
            &mut n as *mut i64 as *mut c_void,
        )
        .then_some(n)
    }
}

/// The `PerformanceStatistics` percentages of each GPU, for each key.
///
/// The driver measures these over the time since anyone last read the
/// statistics, so every key must come from one read: a second read moments
/// later covers only those moments and is nearly always 0.
fn gpu_stats<const N: usize>(keys: [&str; N]) -> Vec<[Option<f32>; N]> {
    services(b"IOAccelerator\0")
        .iter()
        .filter_map(|gpu| {
            let stats = property(gpu, "PerformanceStatistics")?;
            Some(keys.map(|k| dict_int(&stats, k).map(|v| (v as f32).clamp(0.0, 100.0))))
        })
        .collect()
}

/// Whole-system power in watts from the battery controller (laptops only).
fn battery_watts() -> Option<f32> {
    let battery = services(b"AppleSmartBattery\0").into_iter().next()?;
    let telemetry = property(&battery, "PowerTelemetryData")?;
    ["SystemLoad", "SystemPowerIn"]
        .iter()
        .filter_map(|k| dict_int(&telemetry, k))
        .find(|&mw| mw > 0)
        .map(|mw| mw as f32 / 1000.0)
}

// ---------------------------------------------------------------------------
// SMC
// ---------------------------------------------------------------------------

/// The SMC's request and reply, laid out as in Apple's `SMCKeyData_t`.
#[repr(C)]
#[derive(Default, Clone, Copy)]
struct KeyData {
    key: u32,
    vers: [u8; 6],
    p_limit: [u32; 4],
    data_size: u32,
    data_type: u32,
    data_attributes: u8,
    /// The end of the C `keyInfo` struct, padded to 4 bytes.
    _pad: [u8; 3],
    result: u8,
    status: u8,
    data8: u8,
    data32: u32,
    bytes: [u8; 32],
}

const _: () = assert!(size_of::<KeyData>() == 80);

/// The SMC user-client method that takes a [`KeyData`].
const SMC_HANDLE_EVENT: u32 = 2;
const SMC_READ_BYTES: u8 = 5;
const SMC_READ_KEY_INFO: u8 = 9;

/// An open connection to the System Management Controller.
pub struct Smc(IoObject);

impl Smc {
    pub fn open() -> Option<Self> {
        let service = services(b"AppleSMC\0").into_iter().next()?;
        let mut conn = 0;
        let kr = unsafe { IOServiceOpen(service.0, mach_task_self_, 0, &mut conn) };
        (kr == 0 && conn != 0).then_some(Smc(conn))
    }

    fn call(&self, input: &KeyData) -> Option<KeyData> {
        let mut output = KeyData::default();
        let mut size = size_of::<KeyData>();
        let kr = unsafe {
            IOConnectCallStructMethod(
                self.0,
                SMC_HANDLE_EVENT,
                input as *const KeyData as *const c_void,
                size_of::<KeyData>(),
                &mut output as *mut KeyData as *mut c_void,
                &mut size,
            )
        };
        (kr == 0 && output.result == 0).then_some(output)
    }

    /// Read a key: its four-letter type and its bytes.
    fn read(&self, key: &[u8; 4]) -> Option<([u8; 4], Vec<u8>)> {
        let key = u32::from_be_bytes(*key);
        let info = self.call(&KeyData {
            key,
            data8: SMC_READ_KEY_INFO,
            ..Default::default()
        })?;
        let size = (info.data_size as usize).min(32);
        let value = self.call(&KeyData {
            key,
            data_size: info.data_size,
            data8: SMC_READ_BYTES,
            ..Default::default()
        })?;
        Some((info.data_type.to_be_bytes(), value.bytes[..size].to_vec()))
    }

    /// Total system power in watts (`PSTR`).
    pub fn system_watts(&self) -> Option<f32> {
        let (kind, bytes) = self.read(b"PSTR")?;
        decode(&kind, &bytes).filter(|w| w.is_finite() && *w > 0.0)
    }
}

impl Drop for Smc {
    fn drop(&mut self) {
        unsafe { IOServiceClose(self.0) };
    }
}

/// An SMC value as a number, for the types power keys use.
fn decode(kind: &[u8; 4], b: &[u8]) -> Option<f32> {
    let be16 = || Some(u16::from_be_bytes(b.get(..2)?.try_into().ok()?));
    match kind {
        b"flt " => Some(f32::from_le_bytes(b.get(..4)?.try_into().ok()?)),
        b"sp78" => Some(be16()? as i16 as f32 / 256.0),
        b"sp96" => Some(be16()? as i16 as f32 / 64.0),
        b"fpe2" => Some(be16()? as f32 / 4.0),
        b"ui8 " => Some(*b.first()? as f32),
        b"ui16" => Some(be16()? as f32),
        b"ui32" => Some(u32::from_be_bytes(b.get(..4)?.try_into().ok()?) as f32),
        _ => None,
    }
}

/// System power, from the battery controller when there is one and from
/// the SMC otherwise. The SMC connection is opened on first use and kept.
#[derive(Default)]
pub struct Power {
    smc: Option<Option<Smc>>,
}

impl Power {
    pub fn watts(&mut self) -> Option<f32> {
        battery_watts().or_else(|| {
            self.smc
                .get_or_insert_with(Smc::open)
                .as_ref()?
                .system_watts()
        })
    }
}

// ---------------------------------------------------------------------------
// IOReport (private; loaded at run time)
// ---------------------------------------------------------------------------

extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}
const RTLD_LAZY: i32 = 1;
const RTLD_LOCAL: i32 = 4;

type CopyChannelsInGroup =
    unsafe extern "C" fn(CFStringRef, CFStringRef, u64, u64, u64) -> CFDictionaryRef;
type CreateSubscription = unsafe extern "C" fn(
    *const c_void,
    CFMutableDictionaryRef,
    *mut CFMutableDictionaryRef,
    u64,
    CFTypeRef,
) -> CFTypeRef;
type CreateSamples =
    unsafe extern "C" fn(CFTypeRef, CFMutableDictionaryRef, CFTypeRef) -> CFDictionaryRef;
type CreateSamplesDelta =
    unsafe extern "C" fn(CFDictionaryRef, CFDictionaryRef, CFTypeRef) -> CFDictionaryRef;
type ChannelString = unsafe extern "C" fn(CFDictionaryRef) -> CFStringRef;
type SimpleValue = unsafe extern "C" fn(CFDictionaryRef, *mut i32) -> i64;
type StateCount = unsafe extern "C" fn(CFDictionaryRef) -> i32;
type StateName = unsafe extern "C" fn(CFDictionaryRef, i32) -> CFStringRef;
type StateResidency = unsafe extern "C" fn(CFDictionaryRef, i32) -> i64;

/// The IOReport functions used here.
struct IoReportLib {
    copy_channels_in_group: CopyChannelsInGroup,
    create_subscription: CreateSubscription,
    create_samples: CreateSamples,
    create_samples_delta: CreateSamplesDelta,
    channel_name: ChannelString,
    unit_label: ChannelString,
    simple_value: SimpleValue,
    state_count: StateCount,
    state_name: StateName,
    state_residency: StateResidency,
}

impl IoReportLib {
    fn load() -> Option<Self> {
        unsafe {
            let h = dlopen(
                b"/usr/lib/libIOReport.dylib\0".as_ptr() as *const c_char,
                RTLD_LAZY | RTLD_LOCAL,
            );
            if h.is_null() {
                return None;
            }
            let sym = |name: &[u8]| {
                let p = dlsym(h, name.as_ptr() as *const c_char);
                (!p.is_null()).then_some(p)
            };
            Some(Self {
                copy_channels_in_group: std::mem::transmute::<*mut c_void, CopyChannelsInGroup>(
                    sym(b"IOReportCopyChannelsInGroup\0")?,
                ),
                create_subscription: std::mem::transmute::<*mut c_void, CreateSubscription>(sym(
                    b"IOReportCreateSubscription\0",
                )?),
                create_samples: std::mem::transmute::<*mut c_void, CreateSamples>(sym(
                    b"IOReportCreateSamples\0",
                )?),
                create_samples_delta: std::mem::transmute::<*mut c_void, CreateSamplesDelta>(sym(
                    b"IOReportCreateSamplesDelta\0",
                )?),
                channel_name: std::mem::transmute::<*mut c_void, ChannelString>(sym(
                    b"IOReportChannelGetChannelName\0",
                )?),
                unit_label: std::mem::transmute::<*mut c_void, ChannelString>(sym(
                    b"IOReportChannelGetUnitLabel\0",
                )?),
                simple_value: std::mem::transmute::<*mut c_void, SimpleValue>(sym(
                    b"IOReportSimpleGetIntegerValue\0",
                )?),
                state_count: std::mem::transmute::<*mut c_void, StateCount>(sym(
                    b"IOReportStateGetCount\0",
                )?),
                state_name: std::mem::transmute::<*mut c_void, StateName>(sym(
                    b"IOReportStateGetNameForIndex\0",
                )?),
                state_residency: std::mem::transmute::<*mut c_void, StateResidency>(sym(
                    b"IOReportStateGetResidency\0",
                )?),
            })
        }
    }
}

fn string_of(s: CFStringRef) -> String {
    if s.is_null() {
        return String::new();
    }
    let mut buf = [0u8; 128];
    let ok = unsafe {
        CFStringGetCString(
            s,
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as _,
            kCFStringEncodingUTF8,
        )
    };
    if ok == 0 {
        return String::new();
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8_lossy(&buf[..end]).into_owned()
}

/// Joules in one unit of an energy channel.
fn joules_per(unit: &str) -> Option<f64> {
    match unit.trim() {
        "J" => Some(1.0),
        "mJ" => Some(1e-3),
        "uJ" | "µJ" => Some(1e-6),
        "nJ" => Some(1e-9),
        _ => None,
    }
}

/// The engine a channel belongs to, and its number: `AVE0` is ("AVE", 0)
/// and `ANE` alone (M1) is ("ANE", 0). On chips made of two dies (M1 and
/// M2 Ultra) the second die's channels may start `DIE_1_`, and count from
/// 100. A trailing ` Energy` is allowed.
fn engine_of(channel: &str) -> Option<(&str, usize)> {
    let mut name = channel.trim();
    let mut die = 0;
    if let Some(rest) = name.strip_prefix("DIE_") {
        let (d, rest) = rest.split_once('_')?;
        die = d.parse::<usize>().ok()?;
        name = rest;
    }
    let name = name.strip_suffix(" Energy").unwrap_or(name);
    let digits = name.trim_start_matches(|c: char| c.is_ascii_uppercase());
    let prefix = &name[..name.len() - digits.len()];
    if prefix.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n = if digits.is_empty() {
        0
    } else {
        digits.parse().ok()?
    };
    Some((prefix, die * 100 + n))
}

/// Energy used per engine since the previous sample.
#[derive(Debug, Default, Clone, PartialEq)]
struct EnergyDelta {
    /// Joules per scaler channel (`MSR0`, ...).
    scaler: Vec<(String, f64)>,
    /// Joules per Neural Engine, by its number.
    ane: Vec<(usize, f64)>,
    /// Joules per video encoder and decoder channel (`AVE0`, `AVD`), for
    /// chips without "SOC Floor" channels (M1).
    encoder: Vec<(String, f64)>,
    decoder: Vec<(String, f64)>,
}

fn add_to(list: &mut Vec<(String, f64)>, channel: &str, joules: f64) {
    match list.iter_mut().find(|(c, _)| c == channel) {
        Some((_, j)) => *j += joules,
        None => list.push((channel.to_string(), joules)),
    }
}

impl EnergyDelta {
    fn add(&mut self, channel: &str, joules: f64) {
        let Some((prefix, n)) = engine_of(channel) else {
            return;
        };
        match prefix {
            "MSR" => add_to(&mut self.scaler, channel, joules),
            "AVE" => add_to(&mut self.encoder, channel, joules),
            "AVD" => add_to(&mut self.decoder, channel, joules),
            "ANE" => match self.ane.iter_mut().find(|(i, _)| *i == n) {
                Some((_, j)) => *j += joules,
                None => self.ane.push((n, joules)),
            },
            _ => {}
        }
    }
}

/// Which video graph a "SOC Floor" channel belongs to: `AVE0`, `AVE1` are
/// encoders and `AVD` the decoder. Other blocks (and the `-AF-BW` links)
/// are not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Video {
    Encoder,
    Decoder,
}

fn video_of(channel: &str) -> Option<Video> {
    let digits_only = |r: &str| r.bytes().all(|b| b.is_ascii_digit());
    if let Some(r) = channel.strip_prefix("AVE") {
        digits_only(r).then_some(Video::Encoder)
    } else if let Some(r) = channel.strip_prefix("AVD") {
        digits_only(r).then_some(Video::Decoder)
    } else {
        None
    }
}

/// The share of time, 0 to 100, a block held the chip above its lowest
/// voltage (`VMIN`). A video engine only raises it while it is working, so
/// this is how busy it was. `None` when no time was counted.
fn active_percent(states: &[(String, i64)]) -> Option<f32> {
    let total: i64 = states.iter().map(|(_, r)| r.max(&0)).sum();
    if total <= 0 {
        return None;
    }
    let idle: i64 = states
        .iter()
        .filter(|(n, _)| n.trim() == "VMIN")
        .map(|(_, r)| r.max(&0))
        .sum();
    Some(((total - idle) as f64 / total as f64 * 100.0).clamp(0.0, 100.0) as f32)
}

/// A subscription to one IOReport group (and optionally a subgroup).
struct Subscription {
    subscription: Cf,
    channels: Cf,
    previous: Cf,
    at: Instant,
}

impl Subscription {
    fn open(lib: &IoReportLib, group: &str, subgroup: Option<&str>) -> Option<Self> {
        unsafe {
            let group = cf_string(group)?;
            let subgroup = match subgroup {
                Some(s) => Some(cf_string(s)?),
                None => None,
            };
            let all = (lib.copy_channels_in_group)(
                group.0 as CFStringRef,
                subgroup
                    .as_ref()
                    .map_or(std::ptr::null(), |s| s.0 as CFStringRef),
                0,
                0,
                0,
            );
            if all.is_null() {
                return None;
            }
            let all = Cf(all as CFTypeRef);
            let mutable =
                CFDictionaryCreateMutableCopy(kCFAllocatorDefault, 0, all.0 as CFDictionaryRef);
            if mutable.is_null() {
                return None;
            }
            let mutable = Cf(mutable as CFTypeRef);
            let mut subscribed: CFMutableDictionaryRef = std::ptr::null_mut();
            let sub = (lib.create_subscription)(
                std::ptr::null(),
                mutable.0 as CFMutableDictionaryRef,
                &mut subscribed,
                0,
                std::ptr::null(),
            );
            if sub.is_null() || subscribed.is_null() {
                return None;
            }
            let subscription = Cf(sub);
            let channels = Cf(subscribed as CFTypeRef);
            let first = (lib.create_samples)(
                subscription.0,
                channels.0 as CFMutableDictionaryRef,
                std::ptr::null(),
            );
            if first.is_null() {
                return None;
            }
            Some(Self {
                subscription,
                channels,
                previous: Cf(first as CFTypeRef),
                at: Instant::now(),
            })
        }
    }

    /// Call `each` with every channel's change since the previous call.
    /// Returns the seconds that covers.
    fn sample(&mut self, lib: &IoReportLib, mut each: impl FnMut(CFDictionaryRef)) -> Option<f64> {
        unsafe {
            let now = (lib.create_samples)(
                self.subscription.0,
                self.channels.0 as CFMutableDictionaryRef,
                std::ptr::null(),
            );
            if now.is_null() {
                return None;
            }
            let now = Cf(now as CFTypeRef);
            let secs = self.at.elapsed().as_secs_f64().max(1e-3);
            self.at = Instant::now();
            let delta = (lib.create_samples_delta)(
                self.previous.0 as CFDictionaryRef,
                now.0 as CFDictionaryRef,
                std::ptr::null(),
            );
            self.previous = now;
            if delta.is_null() {
                return None;
            }
            let delta = Cf(delta as CFTypeRef);
            let key = cf_string("IOReportChannels")?;
            let list = CFDictionaryGetValue(delta.0 as CFDictionaryRef, key.0);
            if list.is_null() || CFGetTypeID(list) != CFArrayGetTypeID() {
                return None;
            }
            let list = list as CFArrayRef;
            for i in 0..CFArrayGetCount(list) {
                each(CFArrayGetValueAtIndex(list, i) as CFDictionaryRef);
            }
            Some(secs)
        }
    }
}

/// The IOReport channels the Performance page reads.
struct Reports {
    lib: IoReportLib,
    /// "Energy Model": the scaler's and Neural Engines' energy.
    energy: Option<Subscription>,
    /// "PMP" / "SOC Floor": how long the video engines were working.
    floor: Option<Subscription>,
}

impl Reports {
    fn open() -> Option<Self> {
        let lib = IoReportLib::load()?;
        let energy = Subscription::open(&lib, "Energy Model", None);
        let floor = Subscription::open(&lib, "PMP0", Some("SOC Floor"))
            .or_else(|| Subscription::open(&lib, "PMP", Some("SOC Floor")));
        (energy.is_some() || floor.is_some()).then_some(Self { lib, energy, floor })
    }

    /// Energy per engine and the seconds it covers.
    fn energy(&mut self) -> Option<(EnergyDelta, f64)> {
        let lib = &self.lib;
        let mut out = EnergyDelta::default();
        let secs = self.energy.as_mut()?.sample(lib, |ch| unsafe {
            let name = string_of((lib.channel_name)(ch));
            if let Some(scale) = joules_per(&string_of((lib.unit_label)(ch))) {
                let raw = (lib.simple_value)(ch, std::ptr::null_mut());
                out.add(&name, raw.max(0) as f64 * scale);
            }
        })?;
        Some((out, secs))
    }

    /// How busy each encoder and decoder was, in %, by channel name.
    fn video(&mut self) -> Option<Vec<(String, Video, f32)>> {
        let lib = &self.lib;
        let mut out = Vec::new();
        self.floor.as_mut()?.sample(lib, |ch| unsafe {
            let name = string_of((lib.channel_name)(ch));
            let Some(which) = video_of(&name) else {
                return;
            };
            let states: Vec<(String, i64)> = (0..(lib.state_count)(ch).max(0))
                .map(|i| {
                    (
                        string_of((lib.state_name)(ch, i)),
                        (lib.state_residency)(ch, i),
                    )
                })
                .collect();
            if let Some(p) = active_percent(&states) {
                out.push((name, which, p));
            }
        })?;
        Some(out)
    }
}

/// What each reading source answered, for the diagnostic report.
pub fn diagnostics() -> Vec<(String, String)> {
    let yes_no = |b: bool| if b { "yes" } else { "no" }.to_string();
    let pc = |v: Option<f32>| v.map_or("no value".into(), |v| format!("{v:.0}%"));
    let mut out = Vec::new();
    let accelerators = services(b"IOAccelerator\0");
    out.push((
        "IOKit IOAccelerator services".into(),
        accelerators.len().to_string(),
    ));
    let gpus = gpu_stats([
        "Device Utilization %",
        "Renderer Utilization %",
        "Tiler Utilization %",
    ]);
    out.push((
        "  with PerformanceStatistics (GPU meter, Renderer, Tiler)".into(),
        gpus.len().to_string(),
    ));
    for (i, [device, renderer, tiler]) in gpus.iter().enumerate() {
        out.push((
            format!("  GPU {i}"),
            format!(
                "device {}, renderer {}, tiler {}",
                pc(*device),
                pc(*renderer),
                pc(*tiler)
            ),
        ));
    }
    let battery = services(b"AppleSmartBattery\0");
    out.push((
        "AppleSmartBattery (laptop battery)".into(),
        yes_no(!battery.is_empty()),
    ));
    let telemetry = battery
        .first()
        .is_some_and(|b| property(b, "PowerTelemetryData").is_some());
    out.push(("  PowerTelemetryData".into(), yes_no(telemetry)));
    out.push((
        "  battery power".into(),
        battery_watts().map_or("no value".into(), |w| format!("{w:.1} W")),
    ));
    let smc = Smc::open();
    out.push(("SMC connection".into(), yes_no(smc.is_some())));
    out.push((
        "  PSTR (system power)".into(),
        smc.as_ref()
            .and_then(Smc::system_watts)
            .map_or("no value".into(), |w| format!("{w:.1} W")),
    ));
    out.push((
        "IOReport library (video engines, Media Scaler, Neural Engine)".into(),
        yes_no(IoReportLib::load().is_some()),
    ));
    let reports = Reports::open();
    out.push((
        "  Energy Model channels".into(),
        yes_no(reports.as_ref().is_some_and(|r| r.energy.is_some())),
    ));
    out.push((
        "  SOC Floor channels".into(),
        yes_no(reports.as_ref().is_some_and(|r| r.floor.is_some())),
    ));
    // The channel names, which differ from chip to chip.
    let mut names = Vec::new();
    if let Some(r) = reports {
        let Reports { lib, energy, .. } = r;
        if let Some(mut sub) = energy {
            sub.sample(&lib, |ch| unsafe {
                // With its unit when it isn't one this app reads.
                let name = string_of((lib.channel_name)(ch));
                let unit = string_of((lib.unit_label)(ch));
                names.push(if joules_per(&unit).is_some() {
                    name
                } else {
                    format!("{name} [{}]", unit.trim())
                });
            });
        }
        if let Some(lib) = IoReportLib::load() {
            for (group, sub) in [("PMP", None), ("PMP0", None), ("SoC Stats", None)] {
                out.push((
                    format!("  group \"{group}\""),
                    yes_no(Subscription::open(&lib, group, sub).is_some()),
                ));
            }
        }
    }
    // Without the many per-core and memory-cache ones.
    names.retain(|n| {
        !n.contains("DTL")
            && !n.contains("SRAM")
            && !["MCPU", "PCPU", "ECPU", "PACC", "EACC", "MCPM", "PCPM"]
                .iter()
                .any(|p| n.starts_with(p))
    });
    names.sort();
    names.dedup();
    out.push((
        "  Energy Model channel names (without per-core)".into(),
        if names.is_empty() {
            "none".into()
        } else {
            names.join(", ")
        },
    ));
    out
}

/// The Performance page's GPU engines and Neural Engines.
#[derive(Default)]
pub struct Accel {
    /// Opened on first use; `Some(None)` when IOReport isn't available.
    reports: Option<Option<Reports>>,
}

impl Accel {
    pub fn read(&mut self) -> (Engines, Vec<Reading>) {
        let gpus = gpu_stats([
            "Device Utilization %",
            "Renderer Utilization %",
            "Tiler Utilization %",
        ]);
        let mut engines = Engines {
            device: gpus.iter().filter_map(|g| g[0]).reduce(f32::max),
            ..Default::default()
        };
        for (i, [_, renderer, tiler]) in gpus.iter().enumerate() {
            let key = format!("GPU {i}");
            record(&mut engines.renderer, Unit::Percent, &key, *renderer);
            record(&mut engines.tiler, Unit::Percent, &key, *tiler);
        }
        let reports = self.reports.get_or_insert_with(Reports::open).as_mut();
        let (energy, video) = match reports {
            Some(r) => (r.energy(), r.video()),
            None => (None, None),
        };
        for (name, which, p) in video.into_iter().flatten() {
            let slot = match which {
                Video::Encoder => &mut engines.encoder,
                Video::Decoder => &mut engines.decoder,
            };
            record(slot, Unit::Percent, &name, Some(p));
        }
        let had_video = engines.encoder.is_some() || engines.decoder.is_some();
        let mut npus = Vec::new();
        if let Some((e, secs)) = energy {
            // No "SOC Floor" (M1): the video engines' power instead.
            if !had_video {
                for (slot, list) in [
                    (&mut engines.encoder, &e.encoder),
                    (&mut engines.decoder, &e.decoder),
                ] {
                    for (name, j) in list {
                        record(slot, Unit::Watts, name, Some((j / secs) as f32));
                    }
                }
            }
            for (name, j) in &e.scaler {
                record(
                    &mut engines.scaler,
                    Unit::Watts,
                    name,
                    Some((j / secs) as f32),
                );
            }
            let mut ane = e.ane;
            ane.sort_by_key(|(n, _)| *n);
            let count = ane.len();
            npus = ane
                .iter()
                .enumerate()
                .map(|(i, (_, j))| Reading {
                    name: npu_name("Neural Engine", i, count),
                    unit: Unit::Watts,
                    value: Some((j / secs) as f32),
                    lines: Vec::new(),
                })
                .collect();
        }
        if npus.is_empty() {
            // No IOReport: say there is a Neural Engine we can't read
            // (every Apple Silicon Mac has one).
            #[cfg(target_arch = "aarch64")]
            npus.push(Reading {
                name: "Neural Engine".into(),
                unit: Unit::Watts,
                value: None,
                lines: Vec::new(),
            });
        }
        (engines, npus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_engines_are_busy_while_they_raise_the_voltage_floor() {
        assert_eq!(video_of("AVE0"), Some(Video::Encoder));
        assert_eq!(video_of("AVE1"), Some(Video::Encoder));
        assert_eq!(video_of("AVD"), Some(Video::Decoder));
        assert_eq!(video_of("AVE0-AF-BW"), None);
        assert_eq!(video_of("ANE"), None);
        let st = |v: &[(&str, i64)]| -> Vec<(String, i64)> {
            v.iter().map(|(n, r)| (n.to_string(), *r)).collect()
        };
        // Numbers read on an M5 Max decoding 4K HEVC at full speed.
        let p =
            active_percent(&st(&[("VMIN", 28186421), ("VNOM", 0), ("VMAX", 20512774)])).unwrap();
        assert!((p - 42.1).abs() < 0.1, "{p}");
        assert_eq!(
            active_percent(&st(&[("VMIN", 100), ("VMAX", 0)])),
            Some(0.0)
        );
        assert_eq!(
            active_percent(&st(&[("VMIN", 0), ("VMAX", 0)])),
            None,
            "no time counted"
        );
    }

    #[test]
    fn energy_channels_are_grouped_by_engine() {
        assert_eq!(engine_of("AVE0"), Some(("AVE", 0)));
        assert_eq!(engine_of("ANE12"), Some(("ANE", 12)));
        // M1: no number; M1 Ultra: the second die's.
        assert_eq!(engine_of("ANE"), Some(("ANE", 0)));
        assert_eq!(engine_of("DIE_1_ANE"), Some(("ANE", 100)));
        assert_eq!(engine_of("ANE0 Energy"), Some(("ANE", 0)));
        assert_eq!(engine_of("GPU Energy"), Some(("GPU", 0)));
        assert_eq!(engine_of("MCPU0_1"), None);
        assert_eq!(engine_of("ECPU0-AF"), None);
        assert_eq!(engine_of("DIE_x_ANE"), None);
        let mut e = EnergyDelta::default();
        for (ch, j) in [
            ("AVE0", 0.5),
            ("MSR0", 1.0),
            ("ANE1", 2.0),
            ("ANE0", 3.0),
            ("GPU0", 9.0),
            ("AVD", 0.25),
            ("DIE_1_ANE", 4.0),
        ] {
            e.add(ch, j);
        }
        assert_eq!(e.scaler, [("MSR0".to_string(), 1.0)]);
        assert_eq!(e.ane, [(1, 2.0), (0, 3.0), (100, 4.0)]);
        assert_eq!(e.encoder, [("AVE0".to_string(), 0.5)]);
        assert_eq!(e.decoder, [("AVD".to_string(), 0.25)]);
        assert_eq!(joules_per("mJ"), Some(1e-3));
        assert_eq!(joules_per("nJ"), Some(1e-9));
        assert_eq!(joules_per("ms"), None);
    }

    #[test]
    fn this_mac_reports_the_performance_engines() {
        let mut a = Accel::default();
        a.read();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let (e, npus) = a.read();
        for v in [e.renderer, e.tiler].into_iter().flatten() {
            assert_eq!(v.unit, Unit::Percent);
            assert!((0.0..=100.0).contains(&v.value()), "{v:?}");
        }
        for r in &npus {
            assert!(r.value.map_or(true, |w| (0.0..100.0).contains(&w)), "{r:?}");
        }
    }

    #[test]
    fn smc_values_decode_by_type() {
        assert_eq!(decode(b"flt ", &42.5f32.to_le_bytes()), Some(42.5));
        assert_eq!(decode(b"sp78", &[0x10, 0x80]), Some(16.5));
        assert_eq!(decode(b"sp96", &[0x01, 0x00]), Some(4.0));
        assert_eq!(decode(b"fpe2", &[0x00, 0x0a]), Some(2.5));
        assert_eq!(decode(b"ui16", &[0x01, 0x02]), Some(258.0));
        assert_eq!(decode(b"flt ", &[0x00]), None, "too short");
        assert_eq!(decode(b"ch8*", &[0x41]), None, "not a number");
    }

    #[test]
    fn this_mac_reports_sane_values() {
        for w in [battery_watts(), Smc::open().and_then(|s| s.system_watts())]
            .into_iter()
            .flatten()
        {
            assert!((0.1..2000.0).contains(&w), "{w} W");
        }
    }
}
