//! macOS launcher shim for ManxMonitor: the bundle's executable. It collects
//! the files the app was opened with (Finder, the Dock), then runs
//! `manxmonitor-gui`. See `glowingcat_rust_kit::launch`.

fn main() {
    glowingcat_rust_kit::launch::run("manxmonitor-gui");
}
