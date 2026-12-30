# ManxMonitor

A prototype system monitor in Rust and [Slint](https://slint.dev): LED meters, glowing line charts, a top-processes table, selectable color schemes and a dark/light theme. About, splash, license and settings come from [GlowingCatRustKit](https://github.com/richlesh/GlowingCatRustKit).

## Status

Prototype. The Summary, Performance, System Info and Network pages are built; the other sidebar pages are dimmed placeholders.

## What is measured

Data comes from the `sysinfo` crate, so it works the same way on macOS, Linux and Windows.

| Meter | Source | Notes |
|---|---|---|
| CPU, per-process CPU and memory | all platforms | |
| Memory, Swap | all platforms | |
| Disk space, Network rate | all platforms | |
| Temperature | `sysinfo` components | Shows "n/a" when the OS exposes no sensor. Works on Apple Silicon. |
| GPU | IOKit `IOAccelerator` (macOS) | "Device Utilization %" of the busiest GPU. "n/a" on Linux and Windows. |
| Power | IOKit battery telemetry, else SMC `PSTR` (macOS) | Whole-system watts on a 0–150 W meter. "n/a" on Linux and Windows. |

## Performance page

Per-core CPU use (all platforms), then the GPU engines, then one graph per NPU. What each OS can measure without admin rights differs, so each graph shows its unit:

| Graph | macOS | Linux | Windows 11 |
|---|---|---|---|
| Renderer | IOKit `Renderer Utilization %` | fdinfo `render`/`gfx`, amdgpu `gpu_busy_percent`, NVML | PDH `GPU Engine` type `3D` |
| Tiler | IOKit `Tiler Utilization %` | n/a | n/a |
| Video Encoder | IOReport `SOC Floor` `AVE*`: % of time above the lowest voltage | fdinfo `enc*` (Intel: `video`), NVML | `VideoEncode` (AMD: `Video Codec`) |
| Video Decoder | IOReport `SOC Floor` `AVD`: % of time above the lowest voltage | fdinfo `dec*` (Intel: `video`), NVML | `VideoDecode` (AMD: `Video Codec`) |
| Media Scaler | IOReport energy `MSR*`, in watts | fdinfo `video-enhance`/`vecs` (Intel) | `VideoProcessing` |
| NPU | IOReport energy `ANE*`, in watts | `/sys/class/accel`; Intel `npu_busy_time_us` | DXCore NPU adapters, via the same PDH counters |

IOReport is a private macOS framework, loaded at run time; if it is missing those graphs read "n/a". On Linux, fdinfo only covers the current user's processes.

## System Info page

A list of sections (Hardware, Network, Software) and, for the chosen one, a tree of labelled values whose groups open and close. Sections are read when first chosen, off the UI thread, and kept until **Reload**. Large sections (Applications, Fonts) open with their groups closed. Each group lists its overview first, then the rest alphabetically. **Network Overview** shows the active interfaces (up, with an IPv4 or non-link-local IPv6 address) and each one's addresses, subnet mask, router, DNS servers, DHCP client ID, MAC address, speed, duplex and MTU, where the OS reports them.

| | Source |
|---|---|
| macOS | `system_profiler -json`, one data type per section (the same as System Information) |
| Linux | `/sys/class/dmi`, `/proc`, `/sys/class/drm`, `/sys/bus/usb`, `/sys/class/power_supply`, `lscpu -J`, `lsblk -J`, `lspci -vmm`, `ip -j addr` |
| Windows | CIM classes (`Win32_ComputerSystem`, `Win32_Processor`, ...) through PowerShell's `Get-CimInstance` |

## Network page

A LAN scan of one interface's address range (its subnet by default, at most 1024 addresses). **▶** starts a scan and the trash can clears the table. Click a column heading to sort (again for descending) and drag a heading to move the column; the order and sort are saved in the settings file (`lan_columns`, `lan_sort`, `lan_sort_descending`). No admin rights are needed.

| Column | Source |
|---|---|
| Ping | The system `ping`, bound to the interface. Green under 100 ms, yellow slower, red seen in the neighbor table but no reply |
| MAC address, IPv6 Local | The neighbor tables: `arp`/`ndp` (macOS), `ip neigh` (Linux), `Get-NetNeighbor` (Windows) |
| Vendor | The MAC address's IEEE registration (`oui-data`, built in). Randomized addresses have none |
| Hostname | NetBIOS name, else the name its owner gave it over mDNS, else the mDNS or DNS name |
| Identification | An NDI source name (`_ndi._tcp`), else a model from mDNS (AirPlay, Google Cast, device-info), else the UPnP friendly name, else printer and HomeKit hints |
| DNS Name, mDNS Name | Reverse lookups to the interface's DNS server and over mDNS |

macOS hides MAC addresses from apps without Local Network permission; the bundle asks for it through `packaging/Info-extra.plist`, and the page says so when they are hidden. `cargo run -p manxmonitor-core --example lanscan -- en0` runs a scan from the terminal.

## Layout

- `core/`: sampling, history and chart-path generation. No UI; unit-tested.
- `gui/`: the Slint app (`ui/*.slint`) and its controller.
- `launch/`: the macOS launcher shim.

## Build and test

```sh
cargo run -p manxmonitor-gui
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

The UI tests run headless with Slint's testing backend. Release builds and installers are produced by the kit's reusable workflows in `.github/workflows`.

## License

See `LICENSE`.
