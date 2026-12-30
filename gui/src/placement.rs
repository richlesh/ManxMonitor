//! The window's place on screen: saved when it is moved or resized, and
//! restored on the next start, onto a monitor that is still there.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use i_slint_backend_winit::{winit, EventResult, WinitWindowAccessor};
use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, LogicalSize, PhysicalPosition};

use crate::app::{Controller, MainWindow};

/// The window's outer top-left corner in physical pixels (as the OS places
/// it) and its size in logical pixels (so it survives a change of scaling).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: f32,
    pub height: f32,
}

/// A monitor's area in physical pixels, and its scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Monitor {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f32,
}

/// The smallest window the layouts allow (`min-width`, `min-height` in
/// app.slint).
pub const MIN_WIDTH: f32 = 1040.0;
pub const MIN_HEIGHT: f32 = 680.0;

/// How much of the title bar must be on a monitor to count as on screen, in
/// logical pixels: enough to see it and drag the window back.
const GRAB_WIDTH: f32 = 200.0;
const GRAB_HEIGHT: f32 = 24.0;

/// Where to put a saved window on these monitors (the first is the main
/// one). The size is kept within the monitor's, and a window whose title bar
/// is on no monitor (one that was unplugged, or a smaller screen) is centered
/// on the main monitor. `None` when there are no monitors to check against.
pub fn fit(p: Placement, monitors: &[Monitor]) -> Option<Placement> {
    let grab = |m: &Monitor| {
        let left = p.x.max(m.x);
        let right = (p.x + (p.width * m.scale) as i32).min(m.x + m.width as i32);
        let top = p.y.max(m.y);
        let grab_height = (GRAB_HEIGHT * m.scale) as i32;
        let bottom = (p.y + grab_height).min(m.y + m.height as i32);
        right - left >= (GRAB_WIDTH * m.scale) as i32 && bottom - top >= grab_height && p.y >= m.y
    };
    let on = monitors.iter().find(|m| grab(m));
    let m = on.or(monitors.first())?;
    let width = p.width.clamp(
        MIN_WIDTH.min(m.width as f32 / m.scale),
        m.width as f32 / m.scale,
    );
    let height = p.height.clamp(
        MIN_HEIGHT.min(m.height as f32 / m.scale),
        m.height as f32 / m.scale,
    );
    if on.is_some() {
        return Some(Placement { width, height, ..p });
    }
    let (w, h) = ((width * m.scale) as i32, (height * m.scale) as i32);
    Some(Placement {
        x: m.x + (m.width as i32 - w) / 2,
        y: m.y + (m.height as i32 - h) / 2,
        width,
        height,
    })
}

/// Put the window where it was before it is shown, then (once the OS has
/// made it and its monitors are known) move it onto a monitor if it isn't
/// on one, and save its place whenever it moves or changes size.
pub fn restore_and_track(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
    let saved = ctrl.borrow().settings.window;
    if let Some(p) = saved {
        w.window().set_size(LogicalSize::new(p.width, p.height));
        w.window().set_position(PhysicalPosition::new(p.x, p.y));
    }

    // Save a moment after the last move or resize (not on every pixel, and
    // whichever way the app is quit).
    let save_timer = Rc::new(slint::Timer::default());
    let weak = w.as_weak();
    let ctrl = ctrl.clone();
    // The first event comes once the OS has made the window, when its
    // monitors are known; then the saved place is checked and set again.
    let mut placed = saved.is_none();
    w.window().on_winit_window_event(move |window, event| {
        if !placed {
            placed = true;
            if let Some(p) = saved {
                place(window, p);
            }
            return EventResult::Propagate;
        }
        if matches!(
            event,
            winit::event::WindowEvent::Moved(_) | winit::event::WindowEvent::Resized(_)
        ) {
            let (weak, ctrl) = (weak.clone(), ctrl.clone());
            save_timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(500),
                move || {
                    if let Some(w) = weak.upgrade() {
                        save(&w, &ctrl);
                    }
                },
            );
        }
        EventResult::Propagate
    });
}

/// Move the window to `p`, or onto a monitor if `p` is on none. Set even
/// when it fits: before the window existed macOS took the position as the
/// content's corner, below the title bar, while the saved one is the frame's.
fn place(window: &slint::Window, p: Placement) {
    let monitors = window
        .with_winit_window(|ww| ww.available_monitors().map(monitor).collect::<Vec<_>>())
        .unwrap_or_default();
    let f = fit(p, &monitors).unwrap_or(p);
    window.set_size(LogicalSize::new(f.width, f.height));
    window.set_position(PhysicalPosition::new(f.x, f.y));
}

fn monitor(m: winit::monitor::MonitorHandle) -> Monitor {
    let (pos, size) = (m.position(), m.size());
    Monitor {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
        scale: m.scale_factor() as f32,
    }
}

/// Remember where the window is now. A minimized or maximized window keeps
/// its last ordinary place.
fn save(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
    let win = w.window();
    if win.is_minimized() || win.is_maximized() || win.is_fullscreen() {
        return;
    }
    let size = win.size().to_logical(win.scale_factor());
    if size.width < 1.0 || size.height < 1.0 {
        return;
    }
    let pos = win.position();
    let p = Placement {
        x: pos.x,
        y: pos.y,
        width: size.width.round(),
        height: size.height.round(),
    };
    let mut c = ctrl.borrow_mut();
    if c.settings.window != Some(p) {
        c.settings.window = Some(p);
        let _ = c.settings.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN: Monitor = Monitor {
        x: 0,
        y: 0,
        width: 3840,
        height: 2160,
        scale: 2.0,
    };
    /// A second monitor to the right of the main one.
    const RIGHT: Monitor = Monitor {
        x: 3840,
        y: 0,
        width: 1920,
        height: 1080,
        scale: 1.0,
    };

    fn at(x: i32, y: i32, width: f32, height: f32) -> Placement {
        Placement {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_window_on_screen_stays_where_it_was() {
        let p = at(200, 100, 1280.0, 820.0);
        assert_eq!(fit(p, &[MAIN, RIGHT]), Some(p));
        let q = at(4000, 50, 1300.0, 900.0);
        assert_eq!(fit(q, &[MAIN, RIGHT]), Some(q), "on the second monitor");
        // Partly off the right edge is fine while the title bar can be grabbed.
        let r = at(3200, 100, 1280.0, 820.0);
        assert_eq!(fit(r, &[MAIN]), Some(r));
        // A sliver (80 of 1280 points) is not.
        let sliver = at(-2400, 200, 1280.0, 820.0);
        assert_eq!(fit(sliver, &[MAIN]).map(|f| f.x), Some(640));
    }

    #[test]
    fn a_window_on_a_missing_monitor_is_centered_on_the_main_one() {
        let p = at(4000, 50, 1300.0, 900.0);
        // 1300 x 900 logical at scale 2 is 2600 x 1800 physical.
        assert_eq!(fit(p, &[MAIN]), Some(at(620, 180, 1300.0, 900.0)));
        // Above the top of the screen: the title bar can't be reached.
        assert_eq!(
            fit(at(100, -500, 1280.0, 820.0), &[MAIN]).map(|f| f.y),
            Some(260)
        );
    }

    #[test]
    fn a_window_too_big_for_its_monitor_is_shrunk_to_fit() {
        let p = at(3900, 0, 2500.0, 1500.0);
        assert_eq!(fit(p, &[MAIN, RIGHT]), Some(at(3900, 0, 1920.0, 1080.0)));
        // Never below the layouts' minimum unless the monitor is smaller.
        assert_eq!(
            fit(at(10, 10, 300.0, 200.0), &[MAIN]),
            Some(at(10, 10, MIN_WIDTH, MIN_HEIGHT))
        );
    }

    #[test]
    fn with_no_monitors_known_nothing_is_changed() {
        assert_eq!(fit(at(1, 2, 1280.0, 820.0), &[]), None);
    }

    #[test]
    fn the_place_is_saved_in_the_settings() {
        let s = crate::license_mgr::Settings::from_json(
            r#"{"window": {"x": -1200, "y": 40, "width": 1400.0, "height": 900.0}}"#,
        );
        assert_eq!(s.window, Some(at(-1200, 40, 1400.0, 900.0)));
        assert_eq!(crate::license_mgr::Settings::from_json("{}").window, None);
    }
}
