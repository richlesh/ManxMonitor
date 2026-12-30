//! ManxMonitor's data side: what the machine is doing, kept apart from the UI
//! so it can be tested without a window.
//!
//! * [`sampler`]: one [`Snapshot`] of CPU, memory, temperature, network, disk
//!   and the busiest processes, read with `sysinfo` on Linux, macOS and Windows.
//! * [`history`]: a fixed-length series of recent values for a chart.
//! * [`chart`]: turns a series into the SVG path text a Slint `Path` draws.
//! * [`accel`]: the GPU engines and NPUs on the Performance page, read by
//!   `macos`, `linux` or `windows`.
//! * `macos`: GPU use and system power through IOKit (macOS only).
//! * [`info`]: the System Info page's sections, as trees of labelled values.
//! * [`lanscan`]: the Network page's scan of the devices on a LAN.
//! * [`procs`]: the Processes page's process tree, filter and Stop.
//! * [`storage`]: the Storage page's volumes and their space.
//! * [`diagnostics`]: the diagnostic report (Help > Send Diagnostic Report).
//! * [`mail`]: a new email with a file attached, in the user's email program.
//! * [`format`]: sizes, rates, percentages and uptimes as short strings.

pub mod accel;
pub mod chart;
pub mod diagnostics;
pub mod format;
pub mod history;
pub mod info;
pub mod lanscan;
pub mod mail;
// The Linux and Windows parsers are unit-tested on every OS.
#[cfg(any(target_os = "linux", test))]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod procs;
pub mod sampler;
pub mod storage;
#[cfg(any(target_os = "windows", test))]
pub mod windows;

pub use accel::{Reading, Unit};
pub use history::History;
pub use sampler::{ProcessInfo, Sampler, Snapshot};
