# ManxMonitor

A cross-platform system monitor from Glowing Cat Software, built in Rust with
[Slint](https://slint.dev/): LED meters and line charts for the whole machine,
graphs for every CPU core, GPU engine and NPU, the space on every volume, a
System Information browser and a scan of the devices on your local network.

ManxMonitor is built on [GlowingCatRustKit](https://github.com/richlesh/GlowingCatRustKit),
which provides the shared chrome and dialogs (About, startup Splash / donation
reminder, License Key and Settings) and the licensing, theming and packaging
machinery. The sampling and parsing live in a UI-free `core` crate.

Version: 1.3.0

Platforms: Linux (x64, arm64), Windows (x64, arm64) and macOS (arm64).

## Features

- **Summary**: LED meters for CPU, GPU, Power and Temperature; a CPU chart
  with temperature on its own scale; a memory chart; the busiest 5, 10 or 20
  processes; and cards for network rate, disk space, swap and process count.
  GPU use comes from IOKit on macOS and from the 3D engine elsewhere. Power is
  the whole system's draw in watts (macOS: battery telemetry, else the SMC).
  A meter reads "n/a" when the OS can't measure it.
- **CPU/GPU/NPU**: one graph per CPU core, in rows of graphs that are wider
  than tall (8 cores: 2 rows of 4); then the GPU's Total (macOS: it includes compute work no engine shows),
  Renderer, Tiler, Video Encoder, Video Decoder and Media Scaler; then one graph per NPU. Each
  graph shows its unit (busy % or watts), and engines the OS reports
  separately (two encoders, two GPUs) get a line each.
- **Processes**: every process as a tree, applications first (with their
  child processes under them) and background processes second, with name,
  PID, status, user, CPU, memory, thread count and CPU time. Click a heading
  to sort, drag it to move the column, drag its edge to resize it (all
  remembered), filter with words
  or `name:`, `pid:`, `status:` and `user:`, and stop the selected processes
  (after a confirmation) with the stop-sign button.
- **Storage**: a card for every volume and mount point (the startup disk,
  other internal disks, removable drives, disk images and network shares),
  with its name, mount point, kind and file system, the total size, and a bar
  of the space used with the used and free space under it. The bar turns
  amber at 85% full and red at 95%.
- **System Info**: Hardware, Network and Software sections, each overview
  first and the rest alphabetically, shown as a tree whose groups open and
  close. **Network Overview** lists the active interfaces with their
  addresses, subnet mask, router, DNS servers, DHCP client ID, MAC address,
  speed, duplex and MTU. Sections are read on first use, in the background,
  and kept until **Reload**.
- **Network**: a LAN scan of one interface's address range (its subnet by
  default, up to 1,024 addresses). The table shows each device's IPv4 and
  IPv6 link-local address, MAC address, hostname, ping, vendor,
  identification (NDI source name first, then the model from mDNS or UPnP),
  DNS name and mDNS name. Click a heading to sort (again for descending),
  drag a heading to move the column and its edge to resize it; the order,
  widths and sort are remembered. No
  admin rights are needed.
- **Diagnostic report**: **Help > Send Diagnostic Report…** saves a text
  report (a checklist of the meters and graphs that read n/a, the OS,
  hardware, drivers and what each reading source answered; no serial
  numbers, addresses or names) and opens a new email to support with it
  attached (macOS sharing service, Windows Simple MAPI, Linux Thunderbird's
  own compose or `xdg-email`). It is only ever a draft: you send it.
- **Window**: the size and position are saved and restored on the next
  start. A saved place that is no longer on a screen (an unplugged monitor)
  opens centered on the main screen, shrunk to fit if need be.
- **Color schemes**: Neon, Ocean, Amber, Sunset and Mono, and Mono in one
  color each (Red, Orange, Yellow, Lime, Green, Teal, Cyan, Blue, Purple,
  Magenta and Pink), from the **Colors**
  button. Light and Dark themes, a selectable font size, and an update
  interval of 1, 2 or 5 seconds.

- **Menu-bar / system-tray icon** (off by default; turn it on in Settings):
  a small icon redrawn at every update that shows one of the CPU history
  graph, the CPU LED bar, one LED bar per CPU core, the memory, temperature,
  power or GPU history graph, or the GPU LED bar. Click it for a menu to pick
  what it shows, show or hide the main window, or quit. Metrics the machine
  doesn't report are left out of the menu. With the icon on, closing the
  window hides it and the app keeps running.

See the [User Guide](UserGuide.textbundle/text.md).

### The tray icon: how it works and where it is limited

The icon is drawn by `gui/src/tray_render.rs` (a pure function from recent
samples to an RGBA buffer, unit-tested) and shown by `gui/src/tray.rs` with
the [`tray-icon`](https://crates.io/crates/tray-icon) crate, on Slint's own
event loop.

- **macOS**: the menu bar, drawn at 2x for Retina. Dark or light is read from
  the system appearance every few seconds. A menu bar tinted by a wallpaper
  can differ from the system setting.
- **Windows**: the notification area (it may sit under the `^` overflow
  until dragged out). Dark or light follows the taskbar theme.
- **Linux**: a StatusNotifierItem over D-Bus (`ksni`), which needs a desktop
  that shows such icons: KDE Plasma, XFCE, Cinnamon, MATE and similar work.
  Stock GNOME (X11 or Wayland) shows nothing unless the *AppIndicator and
  KStatusNotifierItem Support* extension is installed. Without a host the
  window still hides on close and cannot be brought back from the tray, so
  leave the setting off there. The icon assumes a dark panel.
- One menu event handler: `muda` keeps only the first handler set, so
  `gui/src/tray.rs` owns it and, on macOS, passes the app menu's clicks
  (About, Settings…, Help) on to `menu_macos.rs`. Without that the app menu
  does nothing.
- Why two `tray-icon` versions: 0.24 on macOS and Windows shares the single
  `muda` the Slint backend uses (a second copy fails to link on macOS);
  Linux takes 0.25, which adds the D-Bus backend that does not need GTK.

### Where the numbers come from

| | macOS | Linux | Windows |
|---|---|---|---|
| CPU, memory, disk, network, processes, temperature | `sysinfo` | `sysinfo` | `sysinfo`; temperature from PDH `Thermal Zone Information` |
| GPU engines | IOKit `PerformanceStatistics`; IOReport `SOC Floor` (video engines; `Energy Model` power where there is none, as on M1) | DRM fdinfo (i915, xe, amdgpu, panthor, panfrost, msm, v3d), amdgpu `gpu_busy_percent`, NVML | PDH `GPU Engine` counters |
| NPU | IOReport energy `ANE*` (watts; unnumbered or per-die names on M1) | `/sys/class/accel` | DXCore NPU adapters, PDH counters |
| Power | Battery `PowerTelemetryData`, else SMC `PSTR` | Battery `power_now` while discharging, else a hwmon `system_power` meter | Battery discharge rate (`CallNtPowerInformation`), else PDH `Power Meter` |
| System Info | `system_profiler -json` | `/sys`, `/proc`, `lscpu`, `lsblk`, `lspci`, `ip` | CIM classes through PowerShell |
| Processes | `sysinfo`; `proc_pidinfo` (parent, status, threads); `lsappinfo` (apps) | `sysinfo`; `/proc` (threads, apps by display) | `sysinfo`; Toolhelp (threads), visible windows (apps) |
| Storage | `getmntinfo` (Finder-visible mounts), `sysinfo` (names) | `/proc/self/mounts`, `statvfs`, `/dev/disk/by-label`, `/sys/block` | `sysinfo` |
| LAN scan neighbors | `arp`, `ndp` | `ip neigh` | `Get-NetNeighbor` |

IOReport is a private macOS framework. It is loaded at run time, and the
graphs that use it read "n/a" if it is missing.

## Workspace layout

```
ManxMonitor/
├── Cargo.toml            # workspace (members: core, gui, launch)
├── Cross.toml            # aarch64 Linux cross-build config
├── .cargo/config.toml    # static CRT on Windows
├── core/                 # sampling and parsing (no UI)
│   ├── examples/         # snapshot (one sample) and lanscan (a scan)
│   └── src/
│       ├── sampler.rs     # one Snapshot of the machine
│       ├── history.rs     # fixed-length series for the charts
│       ├── chart.rs       # series to Slint path commands
│       ├── accel.rs       # GPU engines and NPUs (shared model)
│       ├── macos.rs       # IOKit, SMC and IOReport readings
│       ├── linux.rs       # DRM fdinfo, NVML and accel readings
│       ├── windows.rs     # PDH and DXCore readings
│       ├── procs.rs       # process tree, filter and Stop
│       ├── storage.rs     # volumes and mount points, used and free space
│       ├── info.rs        # System Info sections and Network Overview
│       ├── lanscan/       # the LAN scan: probes, DNS wire format, table model
│       ├── diagnostics.rs # the diagnostic report
│       ├── mail.rs        # a new email with an attachment
│       └── format.rs      # sizes, rates, percentages, uptimes
├── gui/                  # the Slint desktop app
│   ├── build.rs          # compiles ui/app.slint; license salt; Windows resources
│   ├── ui/               # app.slint (window, pages), widgets.slint, colors.slint
│   └── src/
│       ├── main.rs
│       ├── app.rs         # controller: sampling thread, dialogs, settings
│       ├── monitor.rs     # Summary and CPU/GPU/NPU page models
│       ├── proc_page.rs   # Processes page
│       ├── storage_page.rs # Storage page
│       ├── diagnostics.rs # Help > Send Diagnostic Report
│       ├── info_page.rs   # System Info page
│       ├── lan_page.rs    # Network page
│       ├── schemes.rs     # color schemes
│       ├── menu_macos.rs  # native macOS menu bar (muda)
│       ├── license.rs     # HMAC salt (git-ignored secret)
│       ├── license_mgr.rs # license validation + persisted Settings
│       └── resources/     # app_icon.png / .ico / .icns / _256.png
├── launch/               # macOS launcher shim
├── packaging/            # .desktop file, Info-extra.plist, Windows installer
└── .github/workflows/    # CI + multi-platform signed Release
```

## Building

```bash
cargo build --workspace
cargo run -p manxmonitor-gui
cargo run -p manxmonitor-core --example snapshot
cargo run -p manxmonitor-core --example lanscan -- en0
```

### Linux build dependencies

```bash
sudo apt-get install -y build-essential libfontconfig-dev \
  libx11-dev libxcursor-dev libxrandr-dev libxi-dev \
  libgl1-mesa-dev libxkbcommon-dev
```

## Testing

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The UI tests run headless with Slint's testing backend. The Linux and Windows
parsers are unit-tested on every OS with sample output.

## Licensing

License keys are derived from the user's email with an HMAC:

```
key = HMAC-SHA256(LICENSE_SALT, email.lowercase().trim())
        -> hex, first 16 chars, uppercased, grouped XXXX-XXXX-XXXX-XXXX
```

The salt lives in `gui/src/license.rs`, which is **git-ignored** (a secret).
On a fresh clone or in CI, `gui/build.rs` writes it from the `LICENSE_SALT`
environment variable (or a placeholder, so the crate still compiles). The key
generator script, `generate_license_key.py`, is also git-ignored and kept
local.

Settings (the saved license, theme, font size, color scheme, update interval,
process count, the column order, widths and sort of the Processes and
Network tables, and the window's size and position) persist to
`~/.config/glowingcat/manxmonitor-settings.json`.

## Packaging

- **macOS**: GlowingCatRustKit's `packaging/macos_bundle.sh <target> <out-dir>`
  (run from this repository's root) builds a signed `.app` + `.dmg` (arm64)
  from `[package.metadata.glowingcat]` in `gui/Cargo.toml`.
  `packaging/Info-extra.plist` adds the Local Network permission the LAN scan
  needs; without it macOS hides other devices' MAC addresses.
- **Windows**: `packaging/windows/manxmonitor.iss` (Inno Setup) builds the
  installer.
- **Linux**: `cargo deb` / `cargo generate-rpm` using the metadata in
  `gui/Cargo.toml`.

The GitHub `Release` workflow (GlowingCatRustKit's shared release workflow)
builds, signs and publishes all of the above. Every package has the version
in its file name (`ManxMonitor-1.3.0-arm64-Setup.exe`, ...). Run it from the Actions tab with
a version such as `1.1.0`, or push a tag such as `1.1.0`. Tick "Dry run" to
build and package without committing, tagging or publishing.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
