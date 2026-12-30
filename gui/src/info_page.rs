//! The System Info page: the section list, loading a section off the UI
//! thread, and opening and closing its groups.
//!
//! The page's state lives in a thread-local on the UI thread, because a
//! loader thread hands its result back through `upgrade_in_event_loop`,
//! whose closure can't carry the window's `Rc` controller.

use std::cell::RefCell;
use std::collections::HashMap;

use manxmonitor_core::info::{self, Node, Section, Tree};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::app::{InfoItem, InfoRow, MainWindow};

/// A section once it has been read: its tree, or why it couldn't be.
enum Loaded {
    Tree(Tree),
    Failed(String),
}

#[derive(Default)]
struct State {
    sections: Vec<Section>,
    loaded: HashMap<&'static str, Loaded>,
    /// Sections being read right now (a click while loading starts no second read).
    loading: Vec<&'static str>,
    current: Option<usize>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Fill in the section list and connect the page's callbacks.
pub fn init(w: &MainWindow) {
    init_with(w, info::sections());
}

fn init_with(w: &MainWindow, sections: Vec<Section>) {
    let mut items = Vec::new();
    let mut group = "";
    for (i, s) in sections.iter().enumerate() {
        if s.group != group {
            group = s.group;
            items.push(InfoItem {
                text: group.into(),
                heading: true,
                index: -1,
            });
        }
        items.push(InfoItem {
            text: s.title.into(),
            heading: false,
            index: i as i32,
        });
    }
    w.set_info_items(ModelRc::new(VecModel::from(items)));
    STATE.with_borrow_mut(|st| {
        *st = State {
            sections,
            ..Default::default()
        }
    });

    let weak = w.as_weak();
    w.on_info_select(move |i| {
        if let Some(w) = weak.upgrade() {
            select(&w, i);
        }
    });
    let weak = w.as_weak();
    w.on_info_toggle(move |row| {
        if let Some(w) = weak.upgrade() {
            toggle(&w, row);
        }
    });
    let weak = w.as_weak();
    w.on_info_reload(move || {
        if let Some(w) = weak.upgrade() {
            reload(&w);
        }
    });
}

/// Show section `i`, reading it first if it hasn't been.
fn select(w: &MainWindow, i: i32) {
    let Some(section) = STATE.with_borrow(|st| st.sections.get(i.max(0) as usize).copied()) else {
        return;
    };
    STATE.with_borrow_mut(|st| st.current = Some(i as usize));
    w.set_info_selected(i);
    w.set_info_title(section.title.to_uppercase().into());
    let need = STATE
        .with_borrow(|st| !st.loaded.contains_key(section.id) && !st.loading.contains(&section.id));
    if need {
        start_loading(w, section.id);
    }
    show(w);
}

fn start_loading(w: &MainWindow, id: &'static str) {
    STATE.with_borrow_mut(|st| st.loading.push(id));
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let result = info::load(id);
        // If the window is gone there is nothing to show it in.
        let _ = weak.upgrade_in_event_loop(move |w| loaded(&w, id, result));
    });
}

/// A section has been read; keep it and show it if it is still the one chosen.
fn loaded(w: &MainWindow, id: &'static str, result: Result<Vec<Node>, String>) {
    STATE.with_borrow_mut(|st| {
        st.loading.retain(|x| *x != id);
        let entry = match result {
            Ok(nodes) => Loaded::Tree(Tree::new(nodes)),
            Err(e) => Loaded::Failed(e),
        };
        st.loaded.insert(id, entry);
    });
    show(w);
}

fn toggle(w: &MainWindow, row: i32) {
    STATE.with_borrow_mut(|st| {
        let id = st.current.and_then(|c| st.sections.get(c)).map(|s| s.id);
        if let Some(Loaded::Tree(t)) = id.and_then(|id| st.loaded.get_mut(id)) {
            t.toggle(row.max(0) as usize);
        }
    });
    show(w);
}

/// Read the chosen section again (hardware comes and goes).
fn reload(w: &MainWindow) {
    let current = STATE.with_borrow_mut(|st| {
        let c = st.current?;
        let id = st.sections.get(c)?.id;
        st.loaded.remove(id);
        Some(c)
    });
    if let Some(c) = current {
        select(w, c as i32);
    }
}

/// Put the chosen section's rows (or its status) on the page.
fn show(w: &MainWindow) {
    let (rows, status) = STATE.with_borrow_mut(|st| {
        let Some(section) = st.current.and_then(|c| st.sections.get(c)).copied() else {
            return (Vec::new(), String::new());
        };
        if st.loading.contains(&section.id) && !st.loaded.contains_key(section.id) {
            return (Vec::new(), "Loading…".to_string());
        }
        match st.loaded.get_mut(section.id) {
            Some(Loaded::Tree(t)) if t.is_empty() => {
                (Vec::new(), "No information found.".to_string())
            }
            Some(Loaded::Tree(t)) => {
                let rows = t
                    .rows()
                    .into_iter()
                    .map(|r| InfoRow {
                        label: r.label.into(),
                        value: r.value.into(),
                        depth: r.depth as i32,
                        has_children: r.has_children,
                        open: r.open,
                    })
                    .collect();
                (rows, String::new())
            }
            Some(Loaded::Failed(e)) => (Vec::new(), format!("Couldn't read this section: {e}")),
            None => (Vec::new(), "Loading…".to_string()),
        }
    });
    w.set_info_rows(ModelRc::new(VecModel::from(rows)));
    w.set_info_status(status.into());
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use slint::Model;

    const SECTIONS: [Section; 3] = [
        Section {
            id: "hw",
            title: "Hardware Overview",
            group: "Hardware",
        },
        Section {
            id: "usb",
            title: "USB",
            group: "Hardware",
        },
        Section {
            id: "net",
            title: "Network",
            group: "Network",
        },
    ];

    /// The page with made-up sections, so no real tool is run.
    pub fn fake(w: &MainWindow) {
        init_with(w, SECTIONS.to_vec());
    }

    fn labels(w: &MainWindow) -> Vec<String> {
        let rows = w.get_info_rows();
        (0..rows.row_count())
            .map(|i| rows.row_data(i).unwrap().label.to_string())
            .collect()
    }

    pub fn exercise(w: &MainWindow) {
        fake(w);
        let items = w.get_info_items();
        let texts: Vec<String> = (0..items.row_count())
            .map(|i| items.row_data(i).unwrap().text.to_string())
            .collect();
        assert_eq!(
            texts,
            ["Hardware", "Hardware Overview", "USB", "Network", "Network"]
        );
        assert!(items.row_data(0).unwrap().heading);
        assert_eq!(items.row_data(4).unwrap().index, 2);

        // Choosing a section shows "Loading…" until its result arrives.
        // (Mark it as loading by hand: the test has no loader thread.)
        STATE.with_borrow_mut(|st| st.loading.push("usb"));
        STATE.with_borrow_mut(|st| st.current = Some(1));
        w.set_info_selected(1);
        show(w);
        assert_eq!(w.get_info_status(), "Loading…");
        loaded(
            w,
            "usb",
            Ok(vec![
                Node::group(
                    "Hub",
                    vec![
                        Node::leaf("Speed", "480 Mb/s"),
                        Node::group("Mouse", vec![Node::leaf("Vendor", "Apple")]),
                    ],
                ),
                Node::leaf("Ports", "4"),
            ]),
        );
        assert_eq!(w.get_info_status(), "");
        assert_eq!(labels(w), ["Hub", "Speed", "Mouse", "Vendor", "Ports"]);
        w.invoke_info_toggle(2); // close Mouse
        assert_eq!(labels(w), ["Hub", "Speed", "Mouse", "Ports"]);
        let mouse = w.get_info_rows().row_data(2).unwrap();
        assert!(mouse.has_children && !mouse.open);
        assert_eq!(mouse.depth, 1);
        w.invoke_info_toggle(0); // close Hub
        assert_eq!(labels(w), ["Hub", "Ports"]);

        // A section that failed says why; an empty one says so.
        loaded(w, "net", Err("ip: not found".into()));
        STATE.with_borrow_mut(|st| st.current = Some(2));
        show(w);
        assert_eq!(
            w.get_info_status(),
            "Couldn't read this section: ip: not found"
        );
        loaded(w, "hw", Ok(Vec::new()));
        STATE.with_borrow_mut(|st| st.current = Some(0));
        show(w);
        assert_eq!(w.get_info_status(), "No information found.");
    }
}
