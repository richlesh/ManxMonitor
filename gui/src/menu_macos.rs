//! Native macOS menu bar (built with [`muda`]). The App, Edit and Help menus
//! come from GlowingCatRustKit; this file adds ManxMonitor's File menu and
//! routes the clicks to the window.
//!
//! Slint 1.18's declarative `MenuBar` always makes its own Application menu
//! and gives no way to put *About…* and *Settings…* in it, so on macOS the
//! whole menu is built here with muda and Slint's default menu bar is turned
//! off (see `app::run`). The muda version is pinned in `Cargo.toml` to the one
//! Slint's winit backend uses, so there is a single `muda` and its
//! process-global `MenuEvent` channel is ours.

use glowingcat_rust_kit::menu_macos::{self, Quit, StandardItem};
use muda::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use slint::ComponentHandle;

use crate::app::MainWindow;

/// Build the native macOS menu, install it as the application menu, and start
/// routing its events to the window.
///
/// The returned [`Menu`] must be kept alive for the lifetime of the app, so the
/// caller should hold on to it (dropping it would tear the menu down).
pub fn install(window: &MainWindow) -> Menu {
    // The App menu, Edit and Help, with Send Diagnostic Report… in Help.
    let parts = menu_macos::standard_parts("ManxMonitor", Quit::System, true);
    let menu = parts.menu;
    parts
        .help
        .append(&MenuItem::with_id(
            ID_DIAGNOSTICS,
            "Send Diagnostic Report…",
            true,
            None,
        ))
        .unwrap();

    // File: just Close Window (Cmd-W), after the App menu and before Edit.
    let file_menu = Submenu::new("File", true);
    menu.insert(&file_menu, 1).unwrap();
    file_menu
        .append_items(&[&PredefinedMenuItem::close_window(None)])
        .unwrap();

    // Install into the shared NSApp. Must run on the main thread (we are).
    menu.init_for_nsapp();
    install_event_handler(window);
    menu
}

/// Receive muda menu events and dispatch them to the window on the UI thread.
fn install_event_handler(window: &MainWindow) {
    let weak = window.as_weak();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        let weak = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(window) = weak.upgrade() {
                dispatch(&window, &event.id);
            }
        });
    }));
}

/// Help > Send Diagnostic Report….
const ID_DIAGNOSTICS: &str = "manxmonitor.send-diagnostics";

/// Route a menu id to the matching window callback. The system Quit and the
/// predefined items are handled by macOS itself.
fn dispatch(window: &MainWindow, id: &MenuId) {
    if id.as_ref() == ID_DIAGNOSTICS {
        window.invoke_send_diagnostics();
        return;
    }
    match menu_macos::standard_item(id.as_ref()) {
        Some(StandardItem::About) => window.invoke_open_about(),
        Some(StandardItem::Settings) => window.invoke_open_settings(),
        Some(StandardItem::License) => window.invoke_open_license(),
        Some(StandardItem::Cut) => window.invoke_edit_cut(),
        Some(StandardItem::Copy) => window.invoke_edit_copy(),
        Some(StandardItem::Paste) => window.invoke_edit_paste(),
        Some(StandardItem::SelectAll) => window.invoke_edit_select_all(),
        Some(StandardItem::Quit) | None => {}
    }
}
