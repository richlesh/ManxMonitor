# PLAN_Tray: menu-bar / system-tray mode for ManxMonitor 1.3.0

## Goal and exact requirements
Add a menu-bar / system-tray mode (macOS menu bar, Windows/Linux tray) where the tray icon, selected by the user, displays one of:
total CPU history graph, total CPU LED bar, individual CPU LED bars, memory history, temperature history, power history, GPU history, GPU LED bar.
The icon is rendered dynamically (small bitmap re-rendered each sample, retina aware, light/dark menubar aware) with a context menu to choose the display mode, show/hide main window, and quit; settings persist.
Use the existing core sampling code and data series; check which metrics exist on this platform and degrade gracefully (hide unavailable ones).
Use the `tray-icon` crate (or equivalent already in the tree) and verify it coexists with the Slint event loop; document platform limits (Wayland/GNOME needing AppIndicator).
Unit-test the icon renderer (pure function from samples to RGBA buffer). Do not leave the app running. Bump version to 1.3.0 (was 1.2.1).
Branch `1.3.0`, worktree mm-130. No push.

## Current state (found)
- Rust workspace: `core` (sampling, no UI), `gui` (Slint 1.18 + i-slint-backend-winit 1.18.1), `launch`. Version in `Cargo.toml` `[workspace.package]` (1.2.1) only; Cargo.lock follows.
- `core::Sampler::sample()` -> `Snapshot` (cpu_percent, cpu_cores, mem_used/total, temperature_c: Option, gpu_percent: Option, power_watts: Option). `core::History` ring buffer.
- `gui/src/app.rs`: sampling thread builds a `Monitor` (`gui/src/monitor.rs`, HISTORY_LEN=120, TEMP_MAX_C=110, POWER_MAX_W=150) and hands updates to the window via `upgrade_in_event_loop`.
- Settings: `license_mgr::Prefs` (serde, defaults, `sanitize`) via GlowingCatRustKit `Settings<Prefs>`.
- macOS menu is native muda 0.19.3 (menu_macos.rs); Slint default menu bar disabled via custom winit backend. Closing the main window quits the app.
- Tests: `cargo test` (core unit tests, gui headless tests via i-slint-backend-testing).

## Design decisions
- OUTCOME: macOS/Windows use tray-icon 0.24.2 (shares muda 0.19.3; two mudas gave duplicate ObjC symbols at link). Linux uses tray-icon 0.25.1 renamed `tray-icon-linux`. Original idea: `tray-icon` 0.25.1, default features off. Linux uses its `ksni` feature (pure D-Bus StatusNotifierItem), NOT libappindicator, because libappindicator needs GTK and a GTK main loop, which does not exist under Slint's winit loop. 0.24.x would share muda 0.19.3 but needs GTK on Linux. Cost: macOS builds carry a second muda (0.20); event channels are separate statics, so no clash.
- Renderer: new pure module `gui/src/tray_icon_render.rs` (no window, no OS): `render(&TraySeries/Mode, data, size_px, palette) -> RgbaImage{w,h,Vec<u8>}`. Modes: CpuGraph, CpuLed, CoreLeds, MemGraph, TempGraph, PowerGraph, GpuGraph, GpuLed.
  Light/dark: macOS menu bar icon rendered with a foreground colour chosen by menubar appearance (white on dark, black on light); on Windows/Linux a fixed light-on-dark-friendly palette with a translucent backing. Alternative (macOS template image, auto-tinted) rejected: loses colour/alpha levels, and tray-icon's template mode is monochrome only. Detect macOS appearance via `defaults read -g AppleInterfaceStyle` (cheap, no objc code), refreshed every few samples; Windows via registry `SystemUsesLightTheme` is out of scope for first cut (use light foreground w/ dark backing pill that works on both).
  Retina: render at 2x pixel size (e.g. 44x44 px for a 22 pt macOS menu bar, 32 px on Win/Linux); macOS icon height 22pt. tray-icon takes RGBA pixels only; on macOS we scale by setting size via the pixel dims, tray-icon scales to menu bar height itself.
- Data: reuse `Monitor` histories; add a small `TrayData` (Vec series per mode + availability) produced by the sampling thread from the same `Snapshot`, sent to the UI thread. Availability: temp/power/gpu = `Option` in Snapshot; a mode is offered only if seen at least once (checked on first samples; menu rebuilt when availability changes).
- Settings: `Prefs.tray_enabled: bool` (default false), `Prefs.tray_mode: String` (id; sanitized to a known id). Also "Show tray icon" toggle in Settings dialog? Smaller: a tray menu cannot be reached if the tray is off, so enable via main window menu/Settings dialog checkbox.
- Quit/Show: context menu items: display modes (checkable), Show/Hide Main Window, Quit. Close-window behaviour: when tray is enabled, closing the window hides it instead of quitting (otherwise tray mode is pointless); Quit in tray quits.
- Event loop coexistence: tray created on the main thread after the Slint platform is set up; menu events via `MenuEvent::set_event_handler` -> `invoke_from_event_loop`. macOS/Windows need the main thread event loop (Slint/winit provides it). Linux ksni runs its own thread.

## Tasks
- [x] 0. PLAN committed
- [x] 1. Add tray-icon dep; confirm tree/build (macOS native; try Linux/Windows `cargo check --target` if toolchains present)
- [x] 2. Renderer module + unit tests
- [x] 3. Prefs: tray_enabled, tray_mode (+ sanitize + tests)
- [x] 4. Tray controller (tray.rs): create/update/destroy, menu, availability, light/dark
- [x] 5. Wire into app.rs (sample feed, hide-on-close when tray on, Settings checkbox)
- [x] 6. Smoke test: run binary headless for a few seconds with tray, then kill; verify no process left
- [x] 7. Docs: README section, UserGuide.textbundle text.md, platform limits
- [x] 8. Version bump to 1.3.0 (own commit)
- [x] 9. Final: cargo test, copy PLAN back, remove worktree

## Verification
`cargo test --workspace`; `cargo clippy`; renderer tests assert buffer size, alpha, LED fill counts, graph pixel presence, determinism, clamping and empty data. Real tray only smoke-tested briefly on macOS (process started then killed). Windows and Linux tray paths untested unless cross-check compiles.

## Risks
- Linux tray behaviour needs an SNI host (KDE; GNOME needs the AppIndicator/KStatusNotifierItem extension; Wayland has no legacy XEmbed fallback). Untestable here.
- Second muda copy on macOS (binary size only).
- (resolved) tray-icon 0.25 MSRV 1.90 > workspace rust-version 1.75 (check what slint already needs).
- macOS appearance detection by `defaults` is a heuristic; can lag a few seconds on theme switch.

## Restart notes
- Worktree: `$KIROCREW_SCRATCH/mm-130` (= /Users/rich/.kiro/crew/scratch/8c91e018/mm-130), branch `1.3.0` from `main` (bd4f131). Main checkout only has this untracked PLAN file.
- Build/test: `cargo build -p manxmonitor-gui`, `cargo test --workspace`. Never push.

## Status at the end
All tasks done. Verified: cargo test --workspace (83 core + 69 gui, incl. 14 renderer tests), clippy clean, cargo check for x86_64-pc-windows-msvc passes for the GUI, Linux only the tray-icon ksni API compiled in a scratch crate (the GUI can't cross-compile here: fontconfig). macOS smoke run: app ran 8 s with the tray enabled, no errors logged, killed; the icon was NOT visually confirmed in a screenshot (menu bar crowded / not found). Untested: Windows and Linux at run time, light-menu-bar look, menu clicks.
