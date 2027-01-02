//! Slint controller for ManxMonitor.
//!
//! Builds the main window, runs the sampling thread that feeds the Summary
//! page, and wires the shared Glowing Cat dialogs (About, Splash, License Key,
//! Settings) to the persisted [`Settings`].

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use manxmonitor_core::Sampler;
use slint::{ComponentHandle, ModelRc, SharedPixelBuffer, SharedString, VecModel};

use crate::license_mgr::{self, Settings, INTERVALS_MS, NAG_EVERY, NAG_EVERY_SWITCHES, TOP_COUNTS};
use crate::monitor::{Monitor, Update};
use crate::schemes;

slint::include_modules!();

/// What the sampling thread reads, and the window changes.
pub(crate) struct Shared {
    interval_ms: AtomicU64,
    top_n: AtomicUsize,
    pub(crate) stop: AtomicBool,
    /// List every process (while the Processes page is on show).
    pub(crate) procs_wanted: AtomicBool,
    /// List every volume (while the Storage page is on show).
    pub(crate) storage_wanted: AtomicBool,
}

/// The persisted settings, the dialog snapshots used to revert live previews on
/// Cancel, and the sampling thread's controls.
pub(crate) struct Controller {
    pub(crate) settings: Settings,
    pub(crate) shared: Arc<Shared>,
    /// Theme (dark?) captured when the Settings dialog opened.
    theme_before_settings: bool,
    /// Font-size index captured when the Settings dialog opened.
    font_index_before_settings: i32,
    /// Page switches this session (for the donation splash).
    page_switches: u64,
    /// Closes the donation splash after a while.
    splash_timer: slint::Timer,
}

/// Show the donation splash; it closes itself after 20 s.
fn show_splash(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
    w.set_show_splash(true);
    let handle = w.as_weak();
    ctrl.borrow().splash_timer.start(
        slint::TimerMode::SingleShot,
        Duration::from_secs(20),
        move || {
            if let Some(w) = handle.upgrade() {
                w.set_show_splash(false);
            }
        },
    );
}

pub fn run() -> Result<(), slint::PlatformError> {
    // macOS: install our own winit backend with Slint's default menu bar
    // disabled. Otherwise Slint installs a default NSApp menu when the window
    // activates and hijacks muda's global menu-event handler, so clicks on our
    // native menu never reach us. Must happen before any window is created.
    #[cfg(target_os = "macos")]
    {
        let backend = i_slint_backend_winit::Backend::builder()
            .with_default_menu_bar(false)
            .build()?;
        slint::platform::set_platform(Box::new(backend))
            .expect("the Slint platform/backend must not be initialized yet");
    }

    let (window, ctrl) = build_window(Settings::load())?;
    crate::tray::init(&window, &ctrl);

    // Windows/Linux use the Slint declarative menu bar; macOS uses the native
    // muda menu installed below.
    #[cfg(not(target_os = "macos"))]
    window.set_use_slint_menubar(true);

    // Count this start; an unlicensed user sees the donation splash on every
    // start (and every NAG_EVERY_SWITCHES-th page switch, see page-switched).
    let due = ctrl.borrow_mut().settings.register_use(NAG_EVERY);
    let _ = ctrl.borrow().settings.save();
    if due {
        show_splash(&window, &ctrl);
    }

    // Where the window was last time, and keep track of it from now on.
    crate::placement::restore_and_track(&window, &ctrl);

    start_sampler(&window, ctrl.borrow().shared.clone());

    #[cfg(target_os = "macos")]
    let _macos_menu = crate::menu_macos::install();

    // Closing the window quits the app and stops the sampling thread.
    let shared = ctrl.borrow().shared.clone();
    // With the tray icon up, closing only hides the window: the icon's menu
    // brings it back or quits.
    window.window().on_close_requested(move || {
        if !crate::tray::active() {
            shared.stop.store(true, Ordering::Relaxed);
            let _ = slint::quit_event_loop();
        }
        slint::CloseRequestResponse::HideWindow
    });

    // Not `window.run()`: that ends when the window is hidden, and a hidden
    // window with the tray icon must keep the app alive.
    window.show()?;
    slint::run_event_loop_until_quit()
}

/// Make the window, apply the saved settings and wire every callback. Used by
/// [`run`] and by the tests (which give it default settings).
fn build_window(
    settings: Settings,
) -> Result<(MainWindow, Rc<RefCell<Controller>>), slint::PlatformError> {
    let window = MainWindow::new()?;

    let shared = Arc::new(Shared {
        interval_ms: AtomicU64::new(settings.refresh_ms),
        top_n: AtomicUsize::new(settings.top_n),
        stop: AtomicBool::new(false),
        procs_wanted: AtomicBool::new(false),
        storage_wanted: AtomicBool::new(false),
    });
    let ctrl = Rc::new(RefCell::new(Controller {
        settings,
        shared,
        theme_before_settings: true,
        font_index_before_settings: 0,
        page_switches: 0,
        splash_timer: slint::Timer::default(),
    }));

    window.set_app_version(SharedString::from(env!("CARGO_PKG_VERSION")));
    // Apple calls its NPU the Neural Engine.
    if cfg!(target_os = "macos") {
        window.set_settings_tray_label("Show icon in the menu bar".into());
        window.set_perf_npu_title("NEURAL ENGINE".into());
    }
    if let Some(icon) = load_app_icon() {
        window.set_app_icon(icon.clone());
        window.set_window_icon(icon);
    }
    window.set_about_licensed(ctrl.borrow().settings.is_licensed());

    let dark = ctrl.borrow().settings.theme_is_dark();
    window.set_theme_dark(dark);
    window.set_settings_theme_index(if dark { 1 } else { 0 });

    let font_idx = ctrl.borrow().settings.font_size_index();
    window.set_settings_font_index(font_idx);
    apply_font_index(&window, font_idx);

    // The Colors menu and the saved scheme.
    let infos: Vec<SchemeInfo> = schemes::SCHEMES
        .iter()
        .map(|s| SchemeInfo {
            name: s.name.into(),
            a: color(s.cpu),
            b: color(s.memory),
            c: color(s.temp),
        })
        .collect();
    window.set_schemes(ModelRc::new(VecModel::from(infos)));
    apply_scheme(
        &window,
        schemes::index_of(&ctrl.borrow().settings.color_scheme),
    );

    wire_callbacks(&window, &ctrl);
    crate::info_page::init(&window);
    crate::lan_page::init(&window, &ctrl);
    crate::proc_page::init(&window, &ctrl);
    crate::storage_page::init(&window, &ctrl);
    crate::diagnostics::init(&window);
    Ok((window, ctrl))
}

/// Read the machine on a worker thread and hand each result to the window.
fn start_sampler(window: &MainWindow, shared: Arc<Shared>) {
    let weak = window.as_weak();
    std::thread::spawn(move || {
        let mut sampler = Sampler::new(shared.top_n.load(Ordering::Relaxed));
        let mut monitor = Monitor::new();
        let mut tray_feed = crate::tray_render::TrayFeed::default();
        // CPU use is measured between two readings, so wait a moment first.
        std::thread::sleep(Duration::from_millis(500));
        while !shared.stop.load(Ordering::Relaxed) {
            sampler.set_top_n(shared.top_n.load(Ordering::Relaxed));
            sampler.set_all_processes(shared.procs_wanted.load(Ordering::Relaxed));
            sampler.set_volumes(shared.storage_wanted.load(Ordering::Relaxed));
            let mut snap = sampler.sample();
            let all = snap.all_processes.take();
            let volumes = snap.volumes.take();
            tray_feed.push(&snap);
            let tray_data = tray_feed.data();
            let update = monitor.update(&snap, shared.interval_ms.load(Ordering::Relaxed));
            let sh = shared.clone();
            if weak
                .upgrade_in_event_loop(move |w| {
                    apply_update(&w, update);
                    crate::tray::update(&tray_data);
                    if let Some(all) = all {
                        crate::proc_page::update(&w, all);
                    }
                    if let Some(v) = volumes {
                        crate::storage_page::update(&w, &v);
                    }
                    sh.procs_wanted
                        .store(crate::proc_page::wanted(&w), Ordering::Relaxed);
                    sh.storage_wanted
                        .store(crate::storage_page::wanted(&w), Ordering::Relaxed);
                })
                .is_err()
            {
                break; // the window is gone
            }
            // Wait in short steps so Quit and a new interval act quickly.
            let started = Instant::now();
            while started.elapsed()
                < Duration::from_millis(shared.interval_ms.load(Ordering::Relaxed))
                && !shared.stop.load(Ordering::Relaxed)
            {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    });
}

/// Bring a model's rows up to date, changing only the rows that differ.
/// Replacing a table's headings would rebuild them, which drops a drag or
/// a resize that is under way.
pub(crate) fn set_if_changed<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    use slint::Model;
    if model.row_count() != rows.len() {
        model.set_vec(rows);
        return;
    }
    for (i, r) in rows.into_iter().enumerate() {
        if model.row_data(i).as_ref() != Some(&r) {
            model.set_row_data(i, r);
        }
    }
}

/// Put one update on the page.
fn apply_update(w: &MainWindow, update: Update) {
    w.set_summary(update.summary);
    w.set_processes(ModelRc::new(VecModel::from(update.processes)));
    w.set_cards(ModelRc::new(VecModel::from(update.cards)));
    let graphs = |g: Vec<crate::monitor::Graph>| {
        let g: Vec<PerfGraph> = g
            .into_iter()
            .map(crate::monitor::Graph::into_slint)
            .collect();
        ModelRc::new(VecModel::from(g))
    };
    w.set_perf_cores(graphs(update.perf.cores));
    w.set_perf_gpu(graphs(update.perf.gpu));
    w.set_perf_gpu_note(update.perf.gpu_note);
    w.set_perf_npu(graphs(update.perf.npu));
}

/// Register every UI callback against the controller.
fn wire_callbacks(window: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
    window.on_open_settings({
        let ctrl = ctrl.clone();
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                open_settings_dialog(&ctrl, &w);
            }
        }
    });
    window.on_quit(|| {
        let _ = slint::quit_event_loop();
    });
    window.on_open_license({
        let ctrl = ctrl.clone();
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                open_license_dialog(&ctrl, &w);
            }
        }
    });
    window.on_open_about({
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                w.set_show_about(true);
            }
        }
    });
    window.on_open_url(|url| {
        let _ = glowingcat_rust_kit::browser::open(&url);
    });
    window.on_about_ok({
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                w.set_show_about(false);
            }
        }
    });
    window.on_page_switched({
        let handle = window.as_weak();
        let ctrl = ctrl.clone();
        move || {
            let due = {
                let mut c = ctrl.borrow_mut();
                c.page_switches += 1;
                c.page_switches % NAG_EVERY_SWITCHES == 0 && !c.settings.is_licensed()
            };
            if let Some(w) = handle.upgrade() {
                if due {
                    show_splash(&w, &ctrl);
                }
            }
        }
    });
    window.on_splash_dismiss({
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                w.set_show_splash(false);
            }
        }
    });
    window.on_license_cancel({
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                w.set_show_license(false);
            }
        }
    });
    window.on_license_key_edited({
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                // Reformat the key and recompute validity live.
                let formatted = license_mgr::format_key(&w.get_license_key());
                if formatted != w.get_license_key().as_str() {
                    w.set_license_key(SharedString::from(formatted.clone()));
                    // Setting `text` doesn't move the caret; nudge the field
                    // to put it back at the end after the reformat.
                    w.set_license_key_cursor_serial(w.get_license_key_cursor_serial() + 1);
                }
                w.set_license_valid(license_mgr::is_valid(&formatted, &w.get_license_email()));
            }
        }
    });
    window.on_license_save({
        let ctrl = ctrl.clone();
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                license_save(&ctrl, &w);
            }
        }
    });
    window.on_settings_cancel({
        let ctrl = ctrl.clone();
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                // Revert any live theme and font-size preview.
                let prev = ctrl.borrow().theme_before_settings;
                w.set_theme_dark(prev);
                w.set_settings_theme_index(if prev { 1 } else { 0 });
                let font_prev = ctrl.borrow().font_index_before_settings;
                w.set_settings_font_index(font_prev);
                apply_font_index(&w, font_prev);
                w.set_show_settings(false);
            }
        }
    });
    window.on_settings_save({
        let ctrl = ctrl.clone();
        let handle = window.as_weak();
        move || {
            if let Some(w) = handle.upgrade() {
                settings_save(&ctrl, &w);
            }
        }
    });
    window.on_theme_changed({
        let handle = window.as_weak();
        move |idx| {
            if let Some(w) = handle.upgrade() {
                // 0 Light, 1 Dark: a live preview until Save.
                w.set_theme_dark(idx != 0);
            }
        }
    });
    window.on_font_size_changed({
        let handle = window.as_weak();
        move |idx| {
            if let Some(w) = handle.upgrade() {
                apply_font_index(&w, idx);
            }
        }
    });
    window.on_scheme_selected({
        let ctrl = ctrl.clone();
        let handle = window.as_weak();
        move |idx| {
            if let Some(w) = handle.upgrade() {
                let idx = (idx.max(0) as usize).min(schemes::SCHEMES.len() - 1);
                apply_scheme(&w, idx);
                // The Colors menu applies at once and is remembered.
                let mut c = ctrl.borrow_mut();
                c.settings.color_scheme = schemes::SCHEMES[idx].name.to_string();
                let _ = c.settings.save();
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Colors, fonts
// ---------------------------------------------------------------------------

fn color([r, g, b]: schemes::Rgb) -> slint::Color {
    slint::Color::from_rgb_u8(r, g, b)
}

/// Draw the meters and charts in a color scheme.
fn apply_scheme(w: &MainWindow, index: usize) {
    let s = &schemes::SCHEMES[index.min(schemes::SCHEMES.len() - 1)];
    let colors = w.global::<MonitorColors>();
    colors.set_cpu(color(s.cpu));
    colors.set_cpu_hot(color(s.cpu_hot));
    colors.set_memory(color(s.memory));
    colors.set_gpu(color(s.gpu));
    colors.set_swap(color(s.swap));
    colors.set_temp_hot(color(s.temp_hot));
    colors.set_temp(color(s.temp));
    colors.set_network(color(s.network));
    colors.set_disk(color(s.disk));
    colors.set_led_text(color(s.led_text));
    w.set_scheme_index(index as i32);
}

/// Compute the pixel size for a Font Size combo index (0 System, 1 Small,
/// 2 Medium, 3 Large) and apply it to the window's base font size.
fn apply_font_index(w: &MainWindow, index: i32) {
    let system_px = glowingcat_rust_kit::sys_colors::system_font_size();
    let px = Settings {
        font_size: Settings::font_size_from_index(index),
        ..Default::default()
    }
    .font_size_px(system_px);
    w.set_base_font_size(px);
}

// ---------------------------------------------------------------------------
// License dialog
// ---------------------------------------------------------------------------

/// Open the License dialog, prefilling the saved email and key.
fn open_license_dialog(ctrl: &Rc<RefCell<Controller>>, w: &MainWindow) {
    let (email, key) = {
        let c = ctrl.borrow();
        (
            c.settings.license_email.clone(),
            license_mgr::format_key(&c.settings.license_key),
        )
    };
    let valid = license_mgr::is_valid(&key, &email);
    w.set_license_email(SharedString::from(email));
    w.set_license_key(SharedString::from(key));
    w.set_license_valid(valid);
    w.set_license_msg(SharedString::from(""));
    w.set_show_license(true);
}

/// Save the license entered in the dialog (validated live in the UI).
fn license_save(ctrl: &Rc<RefCell<Controller>>, w: &MainWindow) {
    let email = w.get_license_email().trim().to_string();
    let key = license_mgr::normalize_key(&w.get_license_key());
    let result = {
        let mut c = ctrl.borrow_mut();
        c.settings.license_email = email;
        c.settings.license_key = key;
        c.settings.save()
    };
    match result {
        Ok(()) => {
            w.set_show_license(false);
            let licensed = ctrl.borrow().settings.is_licensed();
            w.set_about_licensed(licensed);
            if licensed {
                w.set_show_splash(false);
            }
        }
        Err(e) => w.set_license_msg(SharedString::from(format!("Couldn't save settings: {e}"))),
    }
}

// ---------------------------------------------------------------------------
// Settings dialog
// ---------------------------------------------------------------------------

/// Open the Settings dialog, showing the saved values.
fn open_settings_dialog(ctrl: &Rc<RefCell<Controller>>, w: &MainWindow) {
    let dark = ctrl.borrow().settings.theme_is_dark();
    w.set_settings_theme_index(if dark { 1 } else { 0 });
    w.set_theme_dark(dark);
    // Remember what to put back if the dialog is cancelled after a preview.
    ctrl.borrow_mut().theme_before_settings = dark;
    let font_idx = ctrl.borrow().settings.font_size_index();
    w.set_settings_font_index(font_idx);
    apply_font_index(w, font_idx);
    ctrl.borrow_mut().font_index_before_settings = font_idx;
    {
        let c = ctrl.borrow();
        w.set_settings_interval_index(license_mgr::interval_index(c.settings.refresh_ms) as i32);
        w.set_settings_top_index(license_mgr::top_index(c.settings.top_n) as i32);
        w.set_settings_tray_on(c.settings.tray_enabled);
    }
    w.set_show_settings(true);
}

/// Save the Settings dialog's choices and apply them.
fn settings_save(ctrl: &Rc<RefCell<Controller>>, w: &MainWindow) {
    let dark = w.get_settings_theme_index() != 0;
    let font_idx = w.get_settings_font_index();
    let interval =
        INTERVALS_MS[(w.get_settings_interval_index().max(0) as usize).min(INTERVALS_MS.len() - 1)];
    let top_n = TOP_COUNTS[(w.get_settings_top_index().max(0) as usize).min(TOP_COUNTS.len() - 1)];
    let result = {
        let mut c = ctrl.borrow_mut();
        c.settings.theme = if dark { "Dark".into() } else { "Light".into() };
        c.settings.font_size = Settings::font_size_from_index(font_idx);
        c.settings.refresh_ms = interval;
        c.settings.top_n = top_n;
        c.settings.tray_enabled = w.get_settings_tray_on();
        // The sampling thread picks these up on its next round.
        c.shared.interval_ms.store(interval, Ordering::Relaxed);
        c.shared.top_n.store(top_n, Ordering::Relaxed);
        c.settings.save()
    };
    apply_font_index(w, font_idx);
    crate::tray::set_enabled(w.get_settings_tray_on());
    if let Err(e) = result {
        tracing::warn!("couldn't save the settings: {e}");
    }
    w.set_show_settings(false);
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Load the embedded 256 px app icon as a Slint image.
fn load_app_icon() -> Option<slint::Image> {
    let bytes = include_bytes!("resources/app_icon_256.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let mut buf = SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
    buf.make_mut_bytes().copy_from_slice(&img.into_raw());
    Some(slint::Image::from_rgba8(buf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::Monitor;
    use glowingcat_rust_kit as kit;
    use i_slint_backend_testing::ElementHandle;
    use manxmonitor_core::{ProcessInfo, Reading, Snapshot, Unit};
    use slint::Model;

    /// A window on default settings, with settings saved to a throwaway home.
    fn window() -> (MainWindow, Rc<RefCell<Controller>>, tempfile::TempDir) {
        i_slint_backend_testing::init_no_event_loop();
        let home = tempfile::tempdir().unwrap();
        kit::paths::set_home_for_thread(Some(home.path().to_path_buf()));
        let (w, c) = build_window(Settings::from_json("{}")).unwrap();
        w.window().set_size(slint::LogicalSize::new(1280.0, 820.0));
        w.show().unwrap();
        (w, c, home)
    }

    fn shown(w: &MainWindow, label: &str) -> bool {
        ElementHandle::find_by_accessible_label(w, label)
            .next()
            .is_some()
    }

    fn press(w: &MainWindow, label: &str) {
        ElementHandle::find_by_accessible_label(w, label)
            .next()
            .unwrap_or_else(|| panic!("nothing labelled {label}"))
            .invoke_accessible_default_action();
    }

    fn snapshot() -> Snapshot {
        let r = |name: &str, value| Reading {
            name: name.into(),
            unit: Unit::Percent,
            value,
            lines: Vec::new(),
        };
        Snapshot {
            cpu_cores: vec![12.0, 34.0, 56.0],
            gpu_engines: vec![
                r("Renderer", Some(21.0)),
                r("Tiler", None),
                r("Video Encoder", Some(0.0)),
                r("Video Decoder", Some(7.0)),
                r("Media Scaler", Some(0.0)),
            ],
            npus: vec![r("Test NPU", Some(15.0))],
            cpu_percent: 42.0,
            cpu_count: 8,
            mem_total: 16 << 30,
            mem_used: 8 << 30,
            mem_available: 8 << 30,
            swap_total: 0,
            swap_used: 0,
            temperature_c: Some(61.0),
            gpu_percent: Some(33.0),
            power_watts: Some(48.0),
            net_rx_per_sec: 1000,
            net_tx_per_sec: 500,
            disk_total: 100,
            disk_used: 40,
            processes: vec![
                ProcessInfo {
                    pid: 4242,
                    name: "busyproc".into(),
                    cpu_percent: 20.0,
                    memory: 3 << 20,
                },
                ProcessInfo {
                    pid: 7,
                    name: "quietproc".into(),
                    cpu_percent: 1.0,
                    memory: 1 << 20,
                },
            ],
            process_count: 99,
            uptime_secs: 100,
            all_processes: None,
            volumes: None,
            gpu_note: None,
            gpu_total: None,
        }
    }

    #[test]
    fn the_sidebar_lists_the_pages_in_order() {
        let (w, _c, _home) = window();
        let y = |label: &str| {
            ElementHandle::find_by_accessible_label(&w, label)
                .find(|e| {
                    e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button)
                })
                .unwrap_or_else(|| panic!("no {label}"))
                .absolute_position()
                .y
        };
        let order = [
            "Summary",
            "CPU/GPU/NPU",
            "Network",
            "Processes",
            "Storage",
            "System Info",
        ];
        for pair in order.windows(2) {
            assert!(y(pair[0]) < y(pair[1]), "{} above {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn the_page_shows_the_sidebar_and_the_numbers_of_an_update() {
        let (w, _c, _home) = window();
        for item in ["Summary", "CPU/GPU/NPU", "Processes", "Settings", "Colors"] {
            assert!(shown(&w, item), "{item}");
        }
        apply_update(&w, Monitor::new().update(&snapshot(), 1000));
        assert_eq!(w.get_summary().led_title, "CPU 42.0%");
        assert_eq!(w.get_processes().row_count(), 2);
        assert_eq!(w.get_processes().row_data(0).unwrap().name, "busyproc");
        assert_eq!(w.get_cards().row_count(), 4);
        assert!(shown(&w, "quietproc"), "the table shows the process");
        assert!(shown(&w, "TOP 2 CPU PROCESSES"));
        assert!(!shown(&w, "n/a"), "every meter has a reading");
        assert!(shown(&w, "33%") && shown(&w, "48 W"));
        assert!(shown(&w, "61.0 °C"));
    }

    #[test]
    fn the_performance_page_shows_cores_engines_and_npus() {
        let (w, _c, _home) = window();
        apply_update(&w, Monitor::new().update(&snapshot(), 1000));
        assert!(!shown(&w, "Core 1"), "the Summary page is on show");
        press(&w, "CPU/GPU/NPU");
        assert_eq!(w.get_page(), 1);
        for label in [
            "Core 1",
            "Core 3",
            "56%",
            "Renderer",
            "21%",
            "Tiler",
            "Video Encoder",
            "Video Decoder",
            "7%",
            "Media Scaler",
            "Test NPU",
            "15%",
        ] {
            assert!(shown(&w, label), "{label}");
        }
        assert!(shown(&w, "n/a"), "the tiler can't be read");
        assert!(
            !shown(&w, "TOP 2 CPU PROCESSES"),
            "the Summary page is hidden"
        );
        press(&w, "Summary");
        assert!(shown(&w, "TOP 2 CPU PROCESSES"));
        assert!(!shown(&w, "Disks"), "renamed Storage");
    }

    #[test]
    fn every_page_fills_the_window_before_anything_is_read() {
        // An empty layout has a maximum width of zero; on Windows that
        // maximum is the window's, so the window itself shrinks.
        let (w, _c, _home) = window();
        let item = ElementHandle::find_by_accessible_label(&w, "Summary")
            .next()
            .expect("the sidebar");
        // The sidebar's right edge (its padding is 12 px).
        let sidebar = item.absolute_position().x + item.size().width + 12.0;
        for page in [
            "CPU/GPU/NPU",
            "Network",
            "Processes",
            "Storage",
            "System Info",
            "Summary",
        ] {
            press(&w, page);
            // The right edge of the page's furthest element.
            let right = i_slint_backend_testing::ElementQuery::from_root(&w)
                .match_descendants()
                .find_all()
                .iter()
                // On the page, not the window or the sidebar.
                .filter(|e| e.absolute_position().x > sidebar)
                .map(|e| e.absolute_position().x + e.size().width)
                .fold(0.0, f32::max);
            assert!(right > 1200.0, "{page}: reaches {right} of 1280");
        }
    }

    #[test]
    fn a_known_reason_for_na_gpu_graphs_is_shown() {
        let (w, _c, _home) = window();
        let mut snap = snapshot();
        let note = "The Mali GPU (panthor driver) counts its use only while profiling is on.";
        snap.gpu_note = Some(note.into());
        apply_update(&w, Monitor::new().update(&snap, 1000));
        press(&w, "CPU/GPU/NPU");
        assert!(shown(&w, note));
        snap.gpu_note = None;
        apply_update(&w, Monitor::new().update(&snap, 1000));
        assert!(!shown(&w, note));
    }

    #[test]
    fn a_whole_gpu_graph_is_shown_when_the_os_reports_one() {
        let (w, _c, _home) = window();
        let mut snap = snapshot();
        press(&w, "CPU/GPU/NPU");
        apply_update(&w, Monitor::new().update(&snap, 1000));
        assert!(!shown(&w, "GPU Total"));
        snap.gpu_total = Some(82.0);
        apply_update(&w, Monitor::new().update(&snap, 1000));
        assert!(shown(&w, "GPU Total") && shown(&w, "82%"));
    }

    #[test]
    fn eight_cores_are_two_rows_of_four() {
        let (w, _c, _home) = window();
        let mut snap = snapshot();
        snap.cpu_cores = vec![10.0; 8];
        apply_update(&w, Monitor::new().update(&snap, 1000));
        press(&w, "CPU/GPU/NPU");
        let at = |label: &str| {
            let e = ElementHandle::find_by_accessible_label(&w, label)
                .next()
                .unwrap_or_else(|| panic!("{label}"));
            e.absolute_position()
        };
        let (one, four, five) = (at("Core 1"), at("Core 4"), at("Core 5"));
        assert_eq!(one.y, four.y, "cores 1 to 4 on one row");
        assert!(
            five.y > one.y && five.x == one.x,
            "core 5 starts the second row"
        );
    }

    #[test]
    fn the_performance_page_fills_the_window_like_on_windows() {
        let (w, _c, _home) = window();
        let mut snap = snapshot();
        w.set_use_slint_menubar(true);
        // Six cores, two lines per engine (two GPUs), the tiler n/a, no NPU.
        snap.cpu_cores = vec![7.0, 1.0, 0.0, 0.0, 0.0, 0.0];
        for e in &mut snap.gpu_engines {
            if e.value.is_some() {
                e.lines = vec![("a".into(), 0.0), ("b".into(), 0.0)];
            }
        }
        snap.npus.clear();
        let mut m = Monitor::new();
        press(&w, "CPU/GPU/NPU");
        for _ in 0..3 {
            apply_update(&w, m.update(&snap, 1000));
        }
        press(&w, "Summary");
        press(&w, "CPU/GPU/NPU");
        let note = ElementHandle::find_by_accessible_label(&w, "No NPU found")
            .next()
            .expect("the note");
        assert!(note.size().width > 800.0, "{:?}", note.size());
    }

    #[test]
    fn the_performance_page_fills_the_window_without_an_npu() {
        let (w, _c, _home) = window();
        let mut snap = snapshot();
        snap.npus.clear();
        apply_update(&w, Monitor::new().update(&snap, 1000));
        press(&w, "CPU/GPU/NPU");
        let label = ElementHandle::find_by_accessible_label(&w, "No NPU found")
            .next()
            .expect("the note");
        // The window is 1280 wide and the sidebar about 200: the panel's
        // note spans the rest, not the narrow minimum.
        assert!(label.size().width > 800.0, "{:?}", label.size());
    }

    #[test]
    fn the_system_info_page_lists_sections_and_opens_and_closes_groups() {
        let (w, _c, _home) = window();
        crate::info_page::tests::fake(&w);
        press(&w, "System Info");
        assert_eq!(w.get_page(), 2);
        assert_eq!(w.get_info_selected(), 0, "the first section is chosen");
        assert_eq!(w.get_info_title(), "HARDWARE OVERVIEW");
        assert!(shown(&w, "USB") && shown(&w, "Network"));
        crate::info_page::tests::exercise(&w);
    }

    #[test]
    fn the_network_page_sorts_reorders_and_remembers_its_table() {
        let (w, c, _home) = window();
        press(&w, "Network");
        assert_eq!(w.get_page(), 3);
        assert!(shown(&w, "Start Scan") && shown(&w, "Clear Results"));
        assert!(shown(&w, "From IP") && shown(&w, "To IP"));
        assert!(shown(&w, "IPv4 Address") && shown(&w, "Identification"));
        crate::lan_page::tests::exercise(&w, &c);
        // A new window comes back with the saved order and sort.
        drop(w);
        let (w2, _c2) = build_window(Settings::load()).unwrap();
        let cols = w2.get_lan_columns();
        assert_eq!(cols.row_data(2).unwrap().title, "IPv4 Address");
        let vendor = (0..cols.row_count()).find(|&i| cols.row_data(i).unwrap().title == "Vendor");
        assert_eq!(cols.row_data(vendor.unwrap()).unwrap().sort, 2);
    }

    /// Press at the middle of the element labelled `label`, move by `dx`,
    /// and release, as a mouse would.
    fn drag(w: &MainWindow, label: &str, dx: f32) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let e = ElementHandle::find_by_accessible_label(w, label)
            .next()
            .unwrap_or_else(|| panic!("nothing labelled {label}"));
        let (p, size) = (e.absolute_position(), e.size());
        let at = |x: f32| {
            slint::LogicalPosition::new(p.x + size.width / 2.0 + x, p.y + size.height / 2.0)
        };
        let win = w.window();
        let button = PointerEventButton::Left;
        win.dispatch_event(WindowEvent::PointerMoved { position: at(0.0) });
        win.dispatch_event(WindowEvent::PointerPressed {
            position: at(0.0),
            button,
        });
        for step in 1..=4 {
            win.dispatch_event(WindowEvent::PointerMoved {
                position: at(dx * step as f32 / 4.0),
            });
        }
        win.dispatch_event(WindowEvent::PointerReleased {
            position: at(dx),
            button,
        });
    }

    #[test]
    fn the_network_headings_sort_on_click_and_move_on_drag() {
        let (w, c, _home) = window();
        press(&w, "Network");
        let title = |i: usize| w.get_lan_columns().row_data(i).unwrap().title.to_string();
        let sorted = |i: usize| w.get_lan_columns().row_data(i).unwrap().sort;
        assert_eq!(sorted(0), 1, "IPv4 ascending at first");
        drag(&w, "MAC Address", 0.0); // a click
        assert_eq!(sorted(2), 1);
        assert_eq!(sorted(0), 0);
        drag(&w, "MAC Address", 0.0);
        assert_eq!(sorted(2), 2, "a second click: descending");
        // Drag MAC Address left, onto IPv4 Address.
        let ipv4 = ElementHandle::find_by_accessible_label(&w, "IPv4 Address")
            .next()
            .unwrap();
        let mac = ElementHandle::find_by_accessible_label(&w, "MAC Address")
            .next()
            .unwrap();
        let dx = ipv4.absolute_position().x - mac.absolute_position().x;
        drag(&w, "MAC Address", dx);
        assert_eq!(
            (title(0), title(1)),
            ("MAC Address".into(), "IPv4 Address".into())
        );
        assert_eq!(sorted(0), 2, "a drag doesn't change the sort");
        assert_eq!(c.borrow().settings.lan_columns[0], "mac");
        assert_eq!(c.borrow().settings.lan_sort, "mac");
    }

    #[test]
    fn the_processes_page_shows_a_tree_that_sorts_filters_and_stops() {
        let (w, c, _home) = window();
        press(&w, "Processes");
        assert_eq!(w.get_page(), crate::proc_page::PAGE);
        assert!(c.borrow().shared.procs_wanted.load(Ordering::Relaxed));
        assert!(shown(&w, "Stop Process") && shown(&w, "Filter"));
        assert!(shown(&w, "Threads") && shown(&w, "CPU Time"));
        crate::proc_page::tests::exercise(&w, &c);
        // The confirmation dialog's buttons.
        w.invoke_proc_stop();
        assert!(shown(&w, "Cancel"));
        press(&w, "Cancel");
        assert!(!w.get_show_stop_confirm());
        // Order and sort come back in a new window.
        drop(w);
        let (w2, _c2) = build_window(Settings::load()).unwrap();
        assert_eq!(w2.get_proc_columns().row_data(0).unwrap().title, "PID");
        assert_eq!(w2.get_proc_columns().row_data(0).unwrap().sort, 2);
    }

    #[test]
    fn the_process_headings_move_on_drag_both_ways() {
        let (w, _c, _home) = window();
        press(&w, "Processes");
        crate::proc_page::update(&w, crate::proc_page::tests::sample());
        let title = |i: usize| w.get_proc_columns().row_data(i).unwrap().title.to_string();
        let header = |label: &str| {
            ElementHandle::find_by_accessible_label(&w, label)
                .find(|e| {
                    e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button)
                })
                .unwrap()
        };
        let centre = |label: &str| {
            let e = header(label);
            e.absolute_position().x + e.size().width / 2.0
        };
        // Name onto the middle of PID: they swap.
        drag(&w, "Name", centre("PID") - centre("Name"));
        assert_eq!(
            (title(0), title(1)),
            ("PID".into(), "Name".into()),
            "moved right"
        );
        // Name back onto the middle of PID: first again.
        drag(&w, "Name", centre("PID") - centre("Name"));
        assert_eq!(
            (title(0), title(1)),
            ("Name".into(), "PID".into()),
            "moved back left"
        );
        // Memory onto Name.
        drag(&w, "Memory", centre("Name") - centre("Memory"));
        assert_eq!(title(0), "Memory");

        // A drag that spans an update from the sampling thread (once a
        // second) still lands.
        use slint::platform::{PointerEventButton, WindowEvent};
        let e = header("PID");
        let (p, size) = (e.absolute_position(), e.size());
        let y = p.y + size.height / 2.0;
        let start = p.x + size.width / 2.0;
        let to = centre("Memory");
        let win = w.window();
        let button = PointerEventButton::Left;
        let at = |x: f32| slint::LogicalPosition::new(x, y);
        win.dispatch_event(WindowEvent::PointerMoved {
            position: at(start),
        });
        win.dispatch_event(WindowEvent::PointerPressed {
            position: at(start),
            button,
        });
        win.dispatch_event(WindowEvent::PointerMoved {
            position: at((start + to) / 2.0),
        });
        crate::proc_page::update(&w, crate::proc_page::tests::sample());
        win.dispatch_event(WindowEvent::PointerMoved { position: at(to) });
        win.dispatch_event(WindowEvent::PointerReleased {
            position: at(to),
            button,
        });
        assert_eq!(title(0), "PID", "dropped despite the update");
    }

    /// Drag the right edge of the heading labelled `label` by `dx`.
    fn drag_edge(w: &MainWindow, label: &str, dx: f32) {
        use slint::platform::{PointerEventButton, WindowEvent};
        let e = ElementHandle::find_by_accessible_label(w, label)
            .find(|e| e.accessible_role() == Some(i_slint_backend_testing::AccessibleRole::Button))
            .unwrap();
        let (p, size) = (e.absolute_position(), e.size());
        let at = |x: f32| {
            slint::LogicalPosition::new(p.x + size.width - 3.0 + x, p.y + size.height / 2.0)
        };
        let (win, button) = (w.window(), PointerEventButton::Left);
        win.dispatch_event(WindowEvent::PointerMoved { position: at(0.0) });
        win.dispatch_event(WindowEvent::PointerPressed {
            position: at(0.0),
            button,
        });
        for step in 1..=5 {
            win.dispatch_event(WindowEvent::PointerMoved {
                position: at(dx * step as f32 / 5.0),
            });
        }
        win.dispatch_event(WindowEvent::PointerReleased {
            position: at(dx),
            button,
        });
    }

    #[test]
    fn column_edges_resize_and_the_widths_are_remembered() {
        let (w, c, _home) = window();
        let rem = w.get_base_font_size();
        press(&w, "Processes");
        crate::proc_page::update(&w, crate::proc_page::tests::sample());
        let col = |i: usize| w.get_proc_columns().row_data(i).unwrap();
        let (name_w, pid_x) = (col(0).width, col(1).x);
        drag_edge(&w, "Name", 3.0 * rem);
        assert!(
            (col(0).width - (name_w + 3.0)).abs() < 0.05,
            "{} wide",
            col(0).width
        );
        assert!(
            (col(1).x - (pid_x + 3.0)).abs() < 0.05,
            "the next column moves over"
        );
        assert!((c.borrow().settings.proc_widths["name"] - col(0).width).abs() < 1e-4);
        // A click on the heading still sorts; the edge doesn't.
        assert_eq!(col(0).sort, 1);
        // Narrower than the minimum stops at the minimum.
        drag_edge(&w, "PID", -50.0 * rem);
        assert_eq!(col(1).width, crate::license_mgr::MIN_COLUMN_WIDTH);

        press(&w, "Network");
        let lan = |i: usize| w.get_lan_columns().row_data(i).unwrap();
        let mac_w = lan(2).width;
        drag_edge(&w, "MAC Address", 4.0 * rem);
        assert!((lan(2).width - (mac_w + 4.0)).abs() < 0.05);
        assert!(c.borrow().settings.lan_widths.contains_key("mac"));

        drop(w);
        let (w2, _c2) = build_window(Settings::load()).unwrap();
        let w2c = w2.get_proc_columns().row_data(0).unwrap();
        assert!(
            (w2c.width - (name_w + 3.0)).abs() < 0.05,
            "kept in the settings file"
        );
        assert!((w2.get_lan_columns().row_data(2).unwrap().width - (mac_w + 4.0)).abs() < 0.05);
    }

    #[test]
    fn the_storage_page_shows_a_card_per_volume() {
        let (w, c, _home) = window();
        press(&w, "Storage");
        assert_eq!(w.get_page(), crate::storage_page::PAGE);
        assert!(c.borrow().shared.storage_wanted.load(Ordering::Relaxed));
        assert_eq!(w.get_storage_status(), "Reading the volumes…");
        crate::storage_page::update(&w, &crate::storage_page::tests::sample());
        for label in ["Macintosh HD", "Backup"] {
            assert!(shown(&w, label), "{label}");
        }
        assert_eq!(w.get_storage_status(), "2 volumes");
        // The real volumes of this machine, as the sampler reads them.
        crate::storage_page::update(&w, &manxmonitor_core::storage::volumes());
        assert!(w.get_volumes().row_count() >= 1);
    }

    #[test]
    fn a_color_scheme_recolors_the_charts_and_is_remembered() {
        let (w, c, _home) = window();
        let colors = w.global::<MonitorColors>();
        assert_eq!(
            colors.get_cpu(),
            color(schemes::SCHEMES[0].cpu),
            "Neon at first"
        );
        let amber = schemes::index_of("Amber");
        w.invoke_scheme_selected(amber as i32);
        assert_eq!(colors.get_cpu(), color(schemes::SCHEMES[amber].cpu));
        assert_eq!(colors.get_memory(), color(schemes::SCHEMES[amber].memory));
        assert_eq!(w.get_scheme_index(), amber as i32);
        assert_eq!(c.borrow().settings.color_scheme, "Amber");
        let saved = std::fs::read_to_string(Settings::path()).unwrap();
        assert!(saved.contains("\"color_scheme\": \"Amber\""), "{saved}");
        // Out-of-range picks are clamped, not a crash.
        w.invoke_scheme_selected(99);
        assert_eq!(w.get_scheme_index(), schemes::SCHEMES.len() as i32 - 1);
    }

    #[test]
    fn settings_save_the_theme_font_interval_and_process_count() {
        let (w, c, _home) = window();
        w.invoke_open_settings();
        assert!(w.get_show_settings());
        assert!(shown(&w, "Update every"));
        assert!(shown(&w, "Processes shown"));
        let label = w.get_settings_tray_label().to_string();
        assert!(shown(&w, &label), "the tray checkbox");
        assert!(!c.borrow().settings.tray_enabled, "off by default");
        w.set_settings_tray_on(true);
        w.set_settings_theme_index(0);
        w.set_settings_font_index(3);
        w.set_settings_interval_index(2);
        w.set_settings_top_index(0);
        w.invoke_settings_save();
        assert!(!w.get_show_settings());
        let s = &c.borrow().settings;
        assert!(!s.theme_is_dark());
        assert_eq!(s.font_size, "Large");
        assert_eq!(s.refresh_ms, 5000);
        assert_eq!(s.top_n, 5);
        assert!(s.tray_enabled);
        assert_eq!(s.tray_mode, "cpu-graph");
        let shared = &c.borrow().shared;
        assert_eq!(shared.interval_ms.load(Ordering::Relaxed), 5000);
        assert_eq!(shared.top_n.load(Ordering::Relaxed), 5);
    }

    #[test]
    fn cancelling_settings_puts_the_theme_back() {
        let (w, _c, _home) = window();
        w.invoke_open_settings();
        w.invoke_theme_changed(0);
        assert!(!w.get_theme_dark(), "previewed");
        w.invoke_settings_cancel();
        assert!(w.get_theme_dark(), "back to the saved Dark");
        assert!(!w.get_show_settings());
    }

    #[test]
    fn every_tenth_page_switch_shows_the_splash_until_licensed() {
        let (w, c, _home) = window();
        let switch = |n: usize| {
            for i in 0..n {
                press(&w, if i % 2 == 0 { "Storage" } else { "Summary" });
                // Let the `changed page` handler run.
                slint::platform::update_timers_and_animations();
            }
        };
        switch(9);
        assert!(!w.get_show_splash(), "not before the 10th switch");
        press(&w, "Storage"); // the same page again isn't a switch
        slint::platform::update_timers_and_animations();
        assert!(!w.get_show_splash());
        press(&w, "Summary");
        slint::platform::update_timers_and_animations();
        assert!(w.get_show_splash(), "the 10th switch");
        w.invoke_splash_dismiss();
        assert!(!w.get_show_splash());

        let email = "user@example.com";
        c.borrow_mut().settings.license_email = email.into();
        c.borrow_mut().settings.license_key = license_mgr::expected_key(email);
        switch(20);
        assert!(!w.get_show_splash(), "never once licensed");
    }

    #[test]
    fn send_diagnostic_report_says_it_is_preparing_the_report() {
        let (w, _c, home) = window();
        std::fs::create_dir(home.path().join("Downloads")).unwrap();
        w.invoke_send_diagnostics();
        assert!(w.get_show_notice() && w.get_notice_busy());
        assert!(shown(&w, "Preparing the Diagnostic Report"));
        // A second click while it works does nothing.
        w.invoke_send_diagnostics();
        assert!(w.get_notice_busy());
        // The report lands in the (test) Downloads folder.
        let dir = home.path().join("Downloads");
        let start = std::time::Instant::now();
        while std::fs::read_dir(&dir).unwrap().next().is_none() {
            assert!(start.elapsed() < Duration::from_secs(20), "no report");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The macOS app menu's clicks reach the window through the tray's
    /// event handler (muda keeps only the first one set).
    #[cfg(target_os = "macos")]
    #[test]
    fn the_app_menu_items_open_their_dialogs() {
        let (w, c, _home) = window();
        crate::tray::init(&w, &c);
        crate::tray::on_menu(&muda::MenuId::new("kit.settings"));
        assert!(w.get_show_settings(), "Settings…");
        w.set_show_settings(false);
        crate::tray::on_menu(&muda::MenuId::new("kit.about"));
        assert!(w.get_show_about(), "About");
        // The tray's own ids still go to the tray.
        crate::tray::on_menu(&muda::MenuId::new("nothing.known"));
    }

    #[test]
    fn about_opens_and_closes_and_the_license_dialog_checks_the_key() {
        let (w, _c, _home) = window();
        w.invoke_open_about();
        assert!(w.get_show_about());
        assert!(shown(&w, &format!("Version {}", env!("CARGO_PKG_VERSION"))));
        // Unlicensed: the splash's donation link.
        assert!(shown(&w, "Donate at Glowing Cat Software"));
        press(&w, "OK");
        assert!(!w.get_show_about());

        w.invoke_open_license();
        let email = "user@example.com";
        w.set_license_email(email.into());
        w.set_license_key(license_mgr::expected_key(email).to_lowercase().into());
        w.invoke_license_key_edited();
        assert!(w.get_license_valid());
        w.invoke_license_save();
        assert!(!w.get_show_license());
        assert!(w.get_about_licensed());
        w.invoke_open_about();
        assert!(!shown(&w, "Donate at Glowing Cat Software"));
        assert!(shown(
            &w,
            "Thank you for donating to\nGlowing Cat Software!"
        ));
    }
}
