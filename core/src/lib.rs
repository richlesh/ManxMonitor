//! ManxMonitor's data side: what the machine is doing, kept apart from the UI
//! so it can be tested without a window.
//!
//! * [`sampler`]: one [`Snapshot`] of CPU, memory, temperature, network, disk
//!   and the busiest processes, read with `sysinfo` on Linux, macOS and Windows.
//! * [`history`]: a fixed-length series of recent values for a chart.
//! * [`chart`]: turns a series into the SVG path text a Slint `Path` draws.
//! * [`format`]: sizes, rates, percentages and uptimes as short strings.

pub mod chart;
pub mod format;
pub mod history;
pub mod sampler;

pub use history::History;
pub use sampler::{ProcessInfo, Sampler, Snapshot};
