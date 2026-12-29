# ManxMonitor

A prototype system monitor in Rust and [Slint](https://slint.dev): LED meters, glowing line charts, a top-processes table, selectable color schemes and a dark/light theme. About, splash, license and settings come from [GlowingCatRustKit](https://github.com/richlesh/GlowingCatRustKit).

## Status

Prototype. Only the Summary page is built; the other sidebar pages are dimmed placeholders.

## What is measured

Data comes from the `sysinfo` crate, so it works the same way on macOS, Linux and Windows.

| Meter | Source | Notes |
|---|---|---|
| CPU, per-process CPU and memory | all platforms | |
| Memory, Swap | all platforms | |
| Disk space, Network rate | all platforms | |
| Temperature | `sysinfo` components | Shows "n/a" when the OS exposes no sensor. Works on Apple Silicon. |
| Power, GPU | not available | No portable API, so they are left out. |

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
