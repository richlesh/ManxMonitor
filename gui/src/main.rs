//! Slint desktop entry point for ManxMonitor.
// On Windows, mark this as a GUI (windows) subsystem binary so launching it
// does not spawn a console window. Only in release builds, so `cargo run` /
// debug builds still show logs in a terminal.
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod app;
mod diagnostics;
mod info_page;
mod lan_page;
mod license;
mod license_mgr;
#[cfg(target_os = "macos")]
mod menu_macos;
mod monitor;
mod placement;
mod proc_page;
mod schemes;
mod storage_page;
mod tray;
mod tray_render;

fn main() -> Result<(), slint::PlatformError> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    app::run()
}
