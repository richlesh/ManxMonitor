//! The menu-bar (macOS) or system-tray (Windows, Linux) icon: creates it,
//! redraws it for each sample (the picture comes from [`crate::tray_render`])
//! and handles its context menu.
//!
//! Everything here runs on the UI thread. The `tray-icon` crate's icon is not
//! `Send`, so it lives in a thread-local; the sampling thread only sends
//! [`TrayData`] over (see `app::start_sampler`). The icon is created on the
//! first sample after startup, inside Slint's running event loop, because
//! macOS and Windows need the main thread's loop to be running.
//!
//! Linux uses `tray-icon`'s StatusNotifierItem (D-Bus) backend, which needs a
//! desktop that shows those icons (KDE, XFCE, Cinnamon, MATE; GNOME needs the
//! AppIndicator extension). If none is running, [`create`] may succeed
//! without anything showing; the window then still hides on close. See the
//! README.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use slint::ComponentHandle;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
#[cfg(target_os = "linux")]
use tray_icon_linux as tray_icon;

use crate::app::{Controller, MainWindow};
use crate::tray_render::{render, Style, TrayData, TrayMode};

const ID_TOGGLE: &str = "manxmonitor.tray.toggle";
const ID_QUIT: &str = "manxmonitor.tray.quit";
const ID_MODE: &str = "manxmonitor.tray.mode.";

/// How often the menu bar's light/dark appearance is looked up again.
const APPEARANCE_EVERY: Duration = Duration::from_secs(5);

/// Menu-bar icons are 18 pt high on macOS; draw at 2x for Retina and a
/// wider-than-tall picture. Elsewhere tray icons are square.
#[cfg(target_os = "macos")]
const ICON_SIZE: (usize, usize) = (54, 36);
#[cfg(not(target_os = "macos"))]
const ICON_SIZE: (usize, usize) = (32, 32);

struct Live {
    icon: TrayIcon,
    modes: Vec<TrayMode>,
    items: Vec<(TrayMode, CheckMenuItem)>,
    toggle: MenuItem,
}

#[derive(Default)]
struct State {
    ctrl: Option<Rc<RefCell<Controller>>>,
    window: Option<slint::Weak<MainWindow>>,
    live: Option<Live>,
    /// Creating the icon failed; don't retry until the setting is toggled.
    failed: bool,
    dark: Option<(bool, Instant)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Remember the window and settings, and route the menus' clicks: the tray
/// menu's here, and (on macOS) the app menu's on to `menu_macos`.
pub fn init(window: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.ctrl = Some(ctrl.clone());
        s.window = Some(window.as_weak());
    });
    MenuEvent::set_event_handler(Some(|event: MenuEvent| {
        let _ = slint::invoke_from_event_loop(move || on_menu(&event.id));
    }));
}

/// Whether the icon is up (so closing the window may just hide it).
pub fn active() -> bool {
    STATE.with(|s| s.borrow().live.is_some())
}

/// The Settings dialog's "show in menu bar" choice changed.
pub fn set_enabled(on: bool) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.failed = false;
        if !on {
            s.live = None; // dropping the TrayIcon removes it
        }
    });
}

/// Draw the next sample. Creates the icon when the setting is on.
pub fn update(data: &TrayData) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(ctrl) = s.ctrl.clone() else { return };
        let (enabled, wanted) = {
            let c = ctrl.borrow();
            (
                c.settings.tray_enabled,
                TrayMode::from_id(&c.settings.tray_mode).unwrap_or(TrayMode::CpuGraph),
            )
        };
        if !enabled {
            s.live = None;
            return;
        }
        let mode = data.usable(wanted);
        let dark = dark_bar(&mut s);
        let icon = render(
            mode,
            data,
            &Style {
                width: ICON_SIZE.0,
                height: ICON_SIZE.1,
                dark_bar: dark,
            },
        );
        let Ok(image) = Icon::from_rgba(icon.rgba, icon.width as u32, icon.height as u32) else {
            return;
        };
        let visible = s
            .window
            .as_ref()
            .and_then(|w| w.upgrade())
            .is_some_and(|w| w.window().is_visible());
        let modes = data.modes();
        let failed = s.failed;
        let s = &mut *s;
        match &mut s.live {
            Some(live) => {
                let _ = live.icon.set_icon(Some(image));
                if live.modes != modes {
                    let (menu, items, toggle) = build_menu(&modes, mode, visible);
                    live.icon.set_menu(Some(Box::new(menu)));
                    live.items = items;
                    live.toggle = toggle;
                    live.modes = modes;
                }
                for (m, item) in &live.items {
                    item.set_checked(*m == mode);
                }
                live.toggle.set_text(toggle_text(visible));
                let _ = live
                    .icon
                    .set_tooltip(Some(format!("ManxMonitor: {}", mode.label())));
            }
            None if !failed => match create(image, &modes, mode, visible) {
                Ok(live) => s.live = Some(live),
                Err(e) => {
                    tracing::warn!("couldn't create the tray icon: {e}");
                    s.failed = true;
                }
            },
            None => {}
        }
    });
}

fn toggle_text(window_visible: bool) -> &'static str {
    if window_visible {
        "Hide Main Window"
    } else {
        "Show Main Window"
    }
}

fn build_menu(
    modes: &[TrayMode],
    current: TrayMode,
    window_visible: bool,
) -> (Menu, Vec<(TrayMode, CheckMenuItem)>, MenuItem) {
    let menu = Menu::new();
    let mut items = Vec::new();
    for &m in modes {
        let item = CheckMenuItem::with_id(
            format!("{ID_MODE}{}", m.id()),
            m.label(),
            true,
            m == current,
            None,
        );
        let _ = menu.append(&item);
        items.push((m, item));
    }
    let _ = menu.append(&PredefinedMenuItem::separator());
    let toggle = MenuItem::with_id(ID_TOGGLE, toggle_text(window_visible), true, None);
    let _ = menu.append(&toggle);
    let _ = menu.append(&MenuItem::with_id(ID_QUIT, "Quit ManxMonitor", true, None));
    (menu, items, toggle)
}

fn create(
    image: Icon,
    modes: &[TrayMode],
    mode: TrayMode,
    window_visible: bool,
) -> Result<Live, tray_icon::Error> {
    let (menu, items, toggle) = build_menu(modes, mode, window_visible);
    let icon = TrayIconBuilder::new()
        .with_icon(image)
        .with_tooltip(format!("ManxMonitor: {}", mode.label()))
        .with_menu(Box::new(menu))
        .build()?;
    Ok(Live {
        icon,
        modes: modes.to_vec(),
        items,
        toggle,
    })
}

pub(crate) fn on_menu(id: &MenuId) {
    let id = id.as_ref();
    if let Some(mode) = id.strip_prefix(ID_MODE).and_then(TrayMode::from_id) {
        let ctrl = STATE.with(|s| s.borrow().ctrl.clone());
        if let Some(ctrl) = ctrl {
            let mut c = ctrl.borrow_mut();
            c.settings.tray_mode = mode.id().to_string();
            if let Err(e) = c.settings.save() {
                tracing::warn!("couldn't save the settings: {e}");
            }
        }
        // The next sample redraws; show the choice at once on the checkmarks.
        STATE.with(|s| {
            if let Some(live) = &s.borrow().live {
                for (m, item) in &live.items {
                    item.set_checked(*m == mode);
                }
            }
        });
    } else if id == ID_TOGGLE {
        let window = STATE.with(|s| s.borrow().window.as_ref().and_then(|w| w.upgrade()));
        if let Some(w) = window {
            if w.window().is_visible() {
                let _ = w.hide();
            } else {
                let _ = w.show();
                focus(&w);
            }
        }
    } else if id == ID_QUIT {
        let ctrl = STATE.with(|s| s.borrow().ctrl.clone());
        if let Some(ctrl) = ctrl {
            ctrl.borrow().shared.stop.store(true, Ordering::Relaxed);
        }
        let _ = slint::quit_event_loop();
    } else {
        // muda keeps only the first event handler set, and this module sets
        // it, so the app menu's clicks (About, Settings…, Help) arrive here
        // too: hand them on.
        #[cfg(target_os = "macos")]
        {
            let window = STATE.with(|s| s.borrow().window.as_ref().and_then(|w| w.upgrade()));
            if let Some(w) = window {
                crate::menu_macos::dispatch(&w, &MenuId::new(id));
            }
        }
    }
}

/// Bring the window to the front (a hidden window shown again is not
/// necessarily active).
fn focus(w: &MainWindow) {
    use i_slint_backend_winit::WinitWindowAccessor;
    w.window().with_winit_window(|win| win.focus_window());
}

/// Whether the bar the icon sits on is dark, looked up now and then.
fn dark_bar(s: &mut State) -> bool {
    if let Some((dark, at)) = s.dark {
        if at.elapsed() < APPEARANCE_EVERY {
            return dark;
        }
    }
    let dark = system_is_dark();
    s.dark = Some((dark, Instant::now()));
    dark
}

/// macOS: the menu bar follows the system appearance (`AppleInterfaceStyle`
/// is "Dark" only in dark mode). A wallpaper-tinted bar can differ; see the
/// README.
#[cfg(target_os = "macos")]
fn system_is_dark() -> bool {
    std::process::Command::new("defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "Dark")
        .unwrap_or(false)
}

/// Windows: the taskbar's theme (`SystemUsesLightTheme` = 0 is dark).
#[cfg(target_os = "windows")]
fn system_is_dark() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
            "/v",
            "SystemUsesLightTheme",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim_end()
                .ends_with("0x0")
        })
        .unwrap_or(true)
}

/// Linux panels are mostly dark and there is no portable way to ask.
// shortcut: no light-panel detection on Linux; add a setting if users ask.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_is_dark() -> bool {
    true
}
