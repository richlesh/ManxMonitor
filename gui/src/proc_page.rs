//! The Processes page: every process as a tree of applications and
//! background processes, with sortable, movable columns (kept in the
//! settings file), a filter, a multiple selection and Stop.
//!
//! The process list comes with each update from the sampling thread, but
//! only while this page is on show ([`wanted`]). The page's state lives in
//! a thread-local on the UI thread, like the other pages'.

use std::cell::RefCell;
use std::rc::Rc;

use std::sync::atomic::Ordering;

use manxmonitor_core::procs::{self, Column, Filter, Proc, Row, Tree};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use std::collections::BTreeMap;

use crate::app::{Controller, MainWindow, ProcColumn, ProcRow};
use crate::license_mgr::{MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH};

/// The page number of the Processes page in the window.
pub const PAGE: i32 = 4;

struct State {
    order: Vec<Column>,
    sort: (Column, bool),
    filter: Filter,
    tree: Tree,
    procs: Vec<Proc>,
    /// What each visible row is, as last shown.
    rows: Vec<Row>,
    /// Selected processes, by PID, in the order they were picked.
    selected: Vec<u32>,
    /// The PID a Shift-click range starts from.
    anchor: Option<u32>,
    /// The processes the Stop dialog is asking about.
    pending: Vec<(u32, String)>,
    model: Rc<VecModel<ProcRow>>,
    /// Resized columns' widths in rem, by column id.
    widths: BTreeMap<String, f32>,
    /// The headings. Changed only when they change: replacing them while a
    /// heading is being dragged would lose the drag.
    columns: Rc<VecModel<ProcColumn>>,
    loaded: bool,
    /// What Stop did, shown until the next click or filter change.
    message: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            order: Column::ALL.to_vec(),
            sort: (Column::Name, false),
            filter: Filter::default(),
            tree: Tree::default(),
            procs: Vec::new(),
            rows: Vec::new(),
            selected: Vec::new(),
            anchor: None,
            pending: Vec::new(),
            model: Rc::new(VecModel::default()),
            columns: Rc::new(VecModel::default()),
            widths: BTreeMap::new(),
            loaded: false,
            message: None,
        }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Each column's width, in rem, before the user resizes it.
fn default_width(c: Column) -> f32 {
    match c {
        Column::Name => 19.0,
        Column::Pid => 6.0,
        Column::Status => 7.5,
        Column::User => 8.0,
        Column::Cpu => 6.5,
        Column::Memory => 8.0,
        Column::Threads => 6.5,
        Column::CpuTime => 8.0,
    }
}

/// Whether the sampling thread should list every process: while the
/// page is on show.
pub fn wanted(w: &MainWindow) -> bool {
    w.get_page() == PAGE
}

/// Connect the page, with the column order and sort from the settings.
pub fn init(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
    {
        let c = ctrl.borrow();
        let order = procs::column_order(&c.settings.proc_columns);
        let sort = Column::from_id(&c.settings.proc_sort).unwrap_or(Column::Name);
        let descending = c.settings.proc_sort_descending;
        let widths = c.settings.proc_widths.clone();
        STATE.with_borrow_mut(|st| {
            *st = State {
                order,
                widths,
                sort: (sort, descending),
                ..Default::default()
            };
            w.set_proc_rows(ModelRc::from(st.model.clone()));
            w.set_proc_columns(ModelRc::from(st.columns.clone()));
        });
    }
    show(w);

    let weak = w.as_weak();
    let shared = ctrl.borrow().shared.clone();
    w.on_proc_opened(move || {
        // Start listing processes with the next sample.
        shared.procs_wanted.store(true, Ordering::Relaxed);
        if let Some(w) = weak.upgrade() {
            show(&w);
        }
    });
    let weak = w.as_weak();
    let c = ctrl.clone();
    w.on_proc_sort(move |i| {
        if let Some(w) = weak.upgrade() {
            sort_by(&w, &c, i);
        }
    });
    let weak = w.as_weak();
    let c = ctrl.clone();
    w.on_proc_move_column(move |from, x| {
        if let Some(w) = weak.upgrade() {
            move_column(&w, &c, from, x);
        }
    });
    let weak = w.as_weak();
    w.on_proc_resize_column(move |i, rem| {
        if let Some(w) = weak.upgrade() {
            resize(&w, i, rem);
        }
    });
    let c = ctrl.clone();
    w.on_proc_resize_done(move || {
        let widths = STATE.with_borrow(|st| st.widths.clone());
        let mut c = c.borrow_mut();
        if c.settings.proc_widths != widths {
            c.settings.proc_widths = widths;
            let _ = c.settings.save();
        }
    });
    let weak = w.as_weak();
    w.on_proc_toggle(move |r| {
        if let Some(w) = weak.upgrade() {
            toggle(&w, r);
        }
    });
    let weak = w.as_weak();
    w.on_proc_select(move |r, add, range| {
        if let Some(w) = weak.upgrade() {
            select(&w, r, add, range);
        }
    });
    let weak = w.as_weak();
    w.on_proc_filter_changed(move |text| {
        if let Some(w) = weak.upgrade() {
            STATE.with_borrow_mut(|st| {
                st.filter = Filter::parse(&text);
                st.message = None;
            });
            show(&w);
        }
    });
    let weak = w.as_weak();
    w.on_proc_stop(move || {
        if let Some(w) = weak.upgrade() {
            ask_to_stop(&w);
        }
    });
    let weak = w.as_weak();
    w.on_proc_stop_cancel(move || {
        if let Some(w) = weak.upgrade() {
            STATE.with_borrow_mut(|st| st.pending.clear());
            w.set_show_stop_confirm(false);
        }
    });
    let weak = w.as_weak();
    w.on_proc_stop_confirmed(move || {
        if let Some(w) = weak.upgrade() {
            stop_pending(&w);
        }
    });
}

/// A new process list from the sampling thread.
pub fn update(w: &MainWindow, list: Vec<Proc>) {
    STATE.with_borrow_mut(|st| {
        st.selected.retain(|pid| list.iter().any(|p| p.pid == *pid));
        st.procs = list;
        st.loaded = true;
    });
    show(w);
}

fn sort_by(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>, i: i32) {
    let changed = STATE.with_borrow_mut(|st| {
        st.message = None;
        let col = *st.order.get(i.max(0) as usize)?;
        let descending = st.sort == (col, false);
        st.sort = (col, descending);
        Some(st.sort)
    });
    if let Some((col, descending)) = changed {
        let mut c = ctrl.borrow_mut();
        c.settings.proc_sort = col.id().to_string();
        c.settings.proc_sort_descending = descending;
        let _ = c.settings.save();
        drop(c);
        show(w);
    }
}

/// The column a drop at `x` rem lands on.
fn column_at(order: &[Column], widths: &BTreeMap<String, f32>, x: f32) -> usize {
    let mut right = 0.0;
    for (i, c) in order.iter().enumerate() {
        right += widths
            .get(c.id())
            .copied()
            .unwrap_or_else(|| default_width(*c));
        if x < right {
            return i;
        }
    }
    order.len().saturating_sub(1)
}

fn move_column(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>, from: i32, x: f32) {
    let order = STATE.with_borrow_mut(|st| {
        let (from, to) = (
            from.max(0) as usize,
            column_at(&st.order, &st.widths, x.max(0.0)),
        );
        if from == to || from >= st.order.len() {
            return None;
        }
        let c = st.order.remove(from);
        st.order.insert(to, c);
        Some(st.order.clone())
    });
    if let Some(order) = order {
        let mut c = ctrl.borrow_mut();
        c.settings.proc_columns = order.iter().map(|c| c.id().to_string()).collect();
        let _ = c.settings.save();
        drop(c);
        show(w);
    }
}

/// The column at `i` is being resized to `rem` wide.
fn resize(w: &MainWindow, i: i32, rem: f32) {
    let changed = STATE.with_borrow_mut(|st| {
        let c = *st.order.get(i.max(0) as usize)?;
        let rem = rem.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
        (st.width(c) != rem).then(|| st.widths.insert(c.id().to_string(), rem))
    });
    if changed.is_some() {
        show(w);
    }
}

impl State {
    fn width(&self, c: Column) -> f32 {
        self.widths
            .get(c.id())
            .copied()
            .unwrap_or_else(|| default_width(c))
    }
}

/// Open or close a group, or a process's children.
fn toggle(w: &MainWindow, r: i32) {
    STATE.with_borrow_mut(|st| match st.rows.get(r.max(0) as usize) {
        Some(Row::Group { group, .. }) => st.tree.toggle_group(*group),
        Some(Row::Proc { index, .. }) => {
            let pid = st.procs[*index].pid;
            st.tree.toggle(pid);
        }
        None => {}
    });
    show(w);
}

/// A click on a row: select it alone, add it or take it away (Cmd/Ctrl),
/// or select every process from the last click to it (Shift).
fn select(w: &MainWindow, r: i32, add: bool, range: bool) {
    STATE.with_borrow_mut(|st| {
        st.message = None;
        let pid_at = |st: &State, i: usize| match st.rows.get(i) {
            Some(Row::Proc { index, .. }) => Some(st.procs[*index].pid),
            _ => None,
        };
        let r = r.max(0) as usize;
        let Some(pid) = pid_at(st, r) else {
            return; // a heading
        };
        let anchor_row = st
            .anchor
            .and_then(|a| (0..st.rows.len()).find(|&i| pid_at(st, i) == Some(a)));
        match (range, anchor_row) {
            (true, Some(a)) => {
                let (lo, hi) = if a <= r { (a, r) } else { (r, a) };
                let pids: Vec<u32> = (lo..=hi).filter_map(|i| pid_at(st, i)).collect();
                if !add {
                    st.selected.clear();
                }
                for p in pids {
                    if !st.selected.contains(&p) {
                        st.selected.push(p);
                    }
                }
            }
            _ if add => {
                if let Some(i) = st.selected.iter().position(|&p| p == pid) {
                    st.selected.remove(i);
                } else {
                    st.selected.push(pid);
                }
                st.anchor = Some(pid);
            }
            _ => {
                st.selected = vec![pid];
                st.anchor = Some(pid);
            }
        }
    });
    show(w);
}

/// Show the Stop dialog for the selected processes.
fn ask_to_stop(w: &MainWindow) {
    let (pending, refused) = STATE.with_borrow_mut(|st| {
        let mut pending = Vec::new();
        let mut refused = Vec::new();
        for &pid in &st.selected {
            let name = st
                .procs
                .iter()
                .find(|p| p.pid == pid)
                .map(|p| p.name.clone())
                .unwrap_or_default();
            match procs::protected(pid) {
                Some(why) => refused.push(format!("{name} ({pid}) is {why}")),
                None => pending.push((pid, name)),
            }
        }
        st.pending = pending.clone();
        (pending, refused)
    });
    if pending.is_empty() {
        if !refused.is_empty() {
            let msg = format!("Not stopped: {}.", refused.join("; "));
            STATE.with_borrow_mut(|st| st.message = Some(msg));
            show(w);
        }
        return;
    }
    let title = match pending.as_slice() {
        [(pid, name)] => format!("Stop \u{201c}{name}\u{201d} ({pid})?"),
        many => format!("Stop {} processes?", many.len()),
    };
    let mut text = String::new();
    if pending.len() > 1 {
        let names: Vec<String> = pending
            .iter()
            .take(6)
            .map(|(pid, n)| format!("{n} ({pid})"))
            .collect();
        text.push_str(&names.join(", "));
        if pending.len() > 6 {
            text.push_str(&format!(" and {} more", pending.len() - 6));
        }
        text.push_str(".\n\n");
    }
    text.push_str(if cfg!(target_os = "windows") {
        "They are ended at once. Unsaved work in them is lost."
    } else {
        "They are asked to quit. Unsaved work in them may be lost."
    });
    if !refused.is_empty() {
        text.push_str(&format!("\n\nNot stopped: {}.", refused.join("; ")));
    }
    w.set_stop_confirm_title(title.into());
    w.set_stop_confirm_text(text.into());
    w.set_show_stop_confirm(true);
}

fn stop_pending(w: &MainWindow) {
    let pending = STATE.with_borrow_mut(|st| std::mem::take(&mut st.pending));
    w.set_show_stop_confirm(false);
    let mut stopped = Vec::new();
    let mut errors = Vec::new();
    for (pid, name) in pending {
        match procs::stop(pid) {
            Ok(()) => stopped.push(pid),
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    STATE.with_borrow_mut(|st| st.selected.retain(|p| !stopped.contains(p)));
    let mut msg = match stopped.len() {
        0 => String::new(),
        1 => "Stopped 1 process.".to_string(),
        n => format!("Stopped {n} processes."),
    };
    if !errors.is_empty() {
        if !msg.is_empty() {
            msg.push(' ');
        }
        msg.push_str(&errors.join("; "));
    }
    STATE.with_borrow_mut(|st| st.message = (!msg.is_empty()).then_some(msg));
    show(w);
}

/// Put the columns and the visible rows on the page.
fn show(w: &MainWindow) {
    let (total, selected, status) = STATE.with_borrow_mut(|st| {
        st.rows = st.tree.rows(&st.procs, st.sort, &st.filter);
        let mut x = 0.0;
        let columns: Vec<ProcColumn> = st
            .order
            .iter()
            .map(|&c| {
                let col = ProcColumn {
                    title: c.title().into(),
                    x,
                    width: st.width(c),
                    sort: match st.sort {
                        (s, false) if s == c => 1,
                        (s, true) if s == c => 2,
                        _ => 0,
                    },
                    right: c.right_aligned(),
                    tree: c == Column::Name,
                };
                x += st.width(c);
                col
            })
            .collect();
        let rows: Vec<ProcRow> = st
            .rows
            .iter()
            .map(|r| match r {
                Row::Group { group, count, open } => ProcRow {
                    cells: ModelRc::new(VecModel::from(vec![SharedString::from(format!(
                        "{} ({count})",
                        group.title()
                    ))])),
                    group: true,
                    depth: 0,
                    has_children: true,
                    open: *open,
                    selected: false,
                },
                Row::Proc {
                    index,
                    depth,
                    has_children,
                    open,
                } => {
                    let p = &st.procs[*index];
                    let cells: Vec<SharedString> =
                        st.order.iter().map(|c| c.text(p).into()).collect();
                    ProcRow {
                        cells: ModelRc::new(VecModel::from(cells)),
                        group: false,
                        depth: *depth as i32,
                        has_children: *has_children,
                        open: *open,
                        selected: st.selected.contains(&p.pid),
                    }
                }
            })
            .collect();
        // Keep the one model, so the list keeps its scroll position.
        st.model.set_vec(rows);
        crate::app::set_if_changed(&st.columns, columns);
        let matching = st.procs.iter().filter(|p| st.filter.matches(p)).count();
        let sel = match st.selected.len() {
            0 => String::new(),
            n => format!(" · {n} selected"),
        };
        let status = if let Some(m) = &st.message {
            m.clone()
        } else if !st.loaded {
            "Reading the processes…".to_string()
        } else if st.filter.is_empty() {
            format!("{} processes", st.procs.len())
        } else {
            format!("{matching} matching of {} processes", st.procs.len())
        };
        let status = if st.message.is_some() {
            status
        } else {
            format!("{status}{sel}")
        };
        (x, st.selected.len(), status)
    });
    w.set_proc_table_width(total);
    w.set_proc_selected_count(selected as i32);
    w.set_proc_status(status.into());
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use slint::Model;

    fn p(pid: u32, parent: Option<u32>, name: &str, app: bool) -> Proc {
        Proc {
            pid,
            parent,
            name: name.into(),
            status: "Running".into(),
            user: "rich".into(),
            cpu: pid as f32 / 1000.0,
            memory: pid as u64 * 1024,
            threads: Some(3),
            cpu_time_ms: Some(61_000),
            is_app: app,
        }
    }

    /// launchd > idea (app) > java; launchd > cron; Finder (app).
    pub fn sample() -> Vec<Proc> {
        vec![
            p(1, None, "launchd", false),
            p(10, Some(1), "cron", false),
            p(400, Some(1), "Finder", true),
            p(500, Some(1), "idea", true),
            p(501, Some(500), "java", false),
            p(502, Some(500), "fsnotifier", false),
        ]
    }

    pub fn names(w: &MainWindow) -> Vec<String> {
        let rows = w.get_proc_rows();
        (0..rows.row_count())
            .map(|i| {
                let r = rows.row_data(i).unwrap();
                let name_col = (0..w.get_proc_columns().row_count())
                    .position(|c| w.get_proc_columns().row_data(c).unwrap().tree)
                    .unwrap();
                let text = r
                    .cells
                    .row_data(if r.group { 0 } else { name_col })
                    .unwrap();
                format!("{}{text}", "  ".repeat(r.depth as usize))
            })
            .collect()
    }

    pub fn exercise(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
        update(w, sample());
        assert_eq!(
            names(w),
            [
                "Applications (2)",
                "Finder",
                "idea",
                "Background Processes (1)",
                "launchd"
            ]
        );
        // Open idea (row 2) and launchd (row 4 → 6 once idea is open).
        w.invoke_proc_toggle(2);
        assert_eq!(names(w)[2..5], ["idea", "  fsnotifier", "  java"]);
        w.invoke_proc_toggle(6);
        assert_eq!(names(w).last().unwrap(), "  cron");

        // Select java, then Cmd-click Finder, then Shift-click fsnotifier.
        w.invoke_proc_select(4, false, false);
        w.invoke_proc_select(1, true, false);
        assert_eq!(w.get_proc_selected_count(), 2);
        w.invoke_proc_select(3, false, true);
        assert_eq!(STATE.with_borrow(|st| st.selected.clone()), [400, 500, 502]);
        assert!(
            w.get_proc_status().ends_with("· 3 selected"),
            "{}",
            w.get_proc_status()
        );
        w.invoke_proc_select(0, false, false);
        assert_eq!(
            w.get_proc_selected_count(),
            3,
            "a heading doesn't change the selection"
        );

        // Sort by PID, then again for descending; saved.
        let pid_col = STATE
            .with_borrow(|st| st.order.iter().position(|c| *c == Column::Pid))
            .unwrap();
        w.invoke_proc_sort(pid_col as i32);
        w.invoke_proc_sort(pid_col as i32);
        assert_eq!(
            names(w)[1..4],
            ["idea", "  fsnotifier", "  java"],
            "PID descending"
        );
        assert_eq!(ctrl.borrow().settings.proc_sort, "pid");
        assert!(ctrl.borrow().settings.proc_sort_descending);

        // Drag Name (19 rem wide) onto PID (at 19–25 rem).
        w.invoke_proc_move_column(0, 21.0);
        assert_eq!(w.get_proc_columns().row_data(0).unwrap().title, "PID");
        assert_eq!(&ctrl.borrow().settings.proc_columns[..2], ["pid", "name"]);
        assert_eq!(names(w)[1], "idea", "the tree moves with the Name column");

        // Filter.
        w.invoke_proc_filter_changed("name: java".into());
        assert_eq!(names(w), ["Applications (2)", "idea", "  java"]);
        assert_eq!(
            w.get_proc_status(),
            "1 matching of 6 processes · 3 selected"
        );
        w.invoke_proc_filter_changed("status: sleeping".into());
        assert!(names(w).is_empty());
        w.invoke_proc_filter_changed("".into());

        // Stop asks first, and refuses launchd.
        w.invoke_proc_select(6, false, false);
        w.invoke_proc_stop();
        assert!(!w.get_show_stop_confirm());
        assert!(w
            .get_proc_status()
            .contains("core part of the operating system"));
        w.invoke_proc_select(3, false, false);
        w.invoke_proc_stop();
        assert!(w.get_show_stop_confirm());
        assert!(
            w.get_stop_confirm_title().contains("java"),
            "{}",
            w.get_stop_confirm_title()
        );
        w.invoke_proc_stop_cancel();
        assert!(!w.get_show_stop_confirm());
        assert_eq!(w.get_proc_selected_count(), 1, "Cancel stops nothing");
    }

    #[test]
    fn a_drop_lands_on_the_column_under_it() {
        let order = Column::ALL.to_vec();
        let none = BTreeMap::new();
        assert_eq!(column_at(&order, &none, 0.0), 0);
        assert_eq!(column_at(&order, &none, 19.5), 1);
        assert_eq!(column_at(&order, &none, 999.0), order.len() - 1);
    }
}
