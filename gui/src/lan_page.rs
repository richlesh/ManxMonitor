//! The Network page: a scan of the devices on one interface's LAN, in a
//! table whose columns sort and reorder, with the order and sort kept in
//! the settings file.
//!
//! Like the System Info page, its state lives in a thread-local on the UI
//! thread, so the scan thread's updates (sent with `upgrade_in_event_loop`)
//! can reach it.

use std::cell::RefCell;
use std::rc::Rc;

use manxmonitor_core::info::{self, Iface};
use manxmonitor_core::lanscan::{self, Column, Host, Ping, ScanConfig};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use std::collections::BTreeMap;

use crate::app::{Controller, LanColumn, LanRow, MainWindow};
use crate::license_mgr::{MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH};

#[derive(Default)]
struct State {
    order: Vec<Column>,
    sort: Option<(Column, bool)>,
    hosts: Vec<Host>,
    ifaces: Vec<Iface>,
    /// Resized columns' widths in rem, by column id.
    widths: BTreeMap<String, f32>,
    /// The headings, changed only when they change (see the Processes page).
    columns: Rc<VecModel<LanColumn>>,
    /// The interface list is being read, or has been.
    ifaces_asked: bool,
    scanning: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Each column's width, in rem, before the user resizes it.
fn default_width(c: Column) -> f32 {
    match c {
        Column::Ipv4 => 8.0,
        Column::Ipv6 => 15.0,
        Column::Mac => 9.5,
        Column::Hostname => 13.0,
        Column::Ping => 3.5,
        Column::Vendor => 13.0,
        Column::Identification => 16.0,
        Column::Dns => 13.0,
        Column::Mdns => 14.0,
    }
}

/// Connect the page, with the column order and sort from the settings.
pub fn init(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
    {
        let c = ctrl.borrow();
        let order = lanscan::column_order(&c.settings.lan_columns);
        let sort = Column::from_id(&c.settings.lan_sort).unwrap_or(Column::Ipv4);
        let descending = c.settings.lan_sort_descending;
        let widths = c.settings.lan_widths.clone();
        STATE.with_borrow_mut(|st| {
            *st = State {
                order,
                widths,
                sort: Some((sort, descending)),
                ..Default::default()
            };
            w.set_lan_columns(ModelRc::from(st.columns.clone()));
        });
    }
    show(w);

    let weak = w.as_weak();
    w.on_lan_opened(move || {
        if let Some(w) = weak.upgrade() {
            load_interfaces(&w);
        }
    });
    let weak = w.as_weak();
    w.on_lan_iface_selected(move |i| {
        if let Some(w) = weak.upgrade() {
            choose_interface(&w, i);
        }
    });
    let weak = w.as_weak();
    w.on_lan_scan(move || {
        if let Some(w) = weak.upgrade() {
            start_scan(&w);
        }
    });
    let weak = w.as_weak();
    w.on_lan_clear(move || {
        if let Some(w) = weak.upgrade() {
            STATE.with_borrow_mut(|st| st.hosts.clear());
            w.set_lan_status(SharedString::new());
            show(&w);
        }
    });
    let weak = w.as_weak();
    let c = ctrl.clone();
    w.on_lan_sort(move |i| {
        if let Some(w) = weak.upgrade() {
            sort_by(&w, &c, i);
        }
    });
    let weak = w.as_weak();
    w.on_lan_resize_column(move |i, rem| {
        if let Some(w) = weak.upgrade() {
            resize(&w, i, rem);
        }
    });
    let c = ctrl.clone();
    w.on_lan_resize_done(move || {
        let widths = STATE.with_borrow(|st| st.widths.clone());
        let mut c = c.borrow_mut();
        if c.settings.lan_widths != widths {
            c.settings.lan_widths = widths;
            let _ = c.settings.save();
        }
    });
    let weak = w.as_weak();
    let c = ctrl.clone();
    w.on_lan_move_column(move |from, x| {
        if let Some(w) = weak.upgrade() {
            move_column(&w, &c, from, x);
        }
    });
}

/// Read the active interfaces the first time the page opens.
fn load_interfaces(w: &MainWindow) {
    let ask = STATE.with_borrow_mut(|st| !std::mem::replace(&mut st.ifaces_asked, true));
    if !ask {
        return;
    }
    w.set_lan_status("Reading the network interfaces…".into());
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let result = info::active_interfaces();
        let _ = weak.upgrade_in_event_loop(move |w| interfaces_read(&w, result));
    });
}

fn label(i: &Iface) -> String {
    let addr = i.ipv4.first().map(String::as_str).unwrap_or("");
    match &i.title {
        Some(t) if *t != i.name => format!("{t} ({}) {addr}", i.name),
        _ => format!("{} {addr}", i.name),
    }
}

fn interfaces_read(w: &MainWindow, result: Result<Vec<Iface>, String>) {
    match result {
        Ok(list) => {
            // A LAN scan needs an IPv4 address to scan around.
            let list: Vec<Iface> = list.into_iter().filter(|i| !i.ipv4.is_empty()).collect();
            let labels: Vec<SharedString> = list.iter().map(|i| label(i).into()).collect();
            w.set_lan_interfaces(ModelRc::new(VecModel::from(labels)));
            let empty = list.is_empty();
            STATE.with_borrow_mut(|st| st.ifaces = list);
            if empty {
                w.set_lan_status("No active interface has an IPv4 address.".into());
            } else {
                w.set_lan_status(SharedString::new());
                w.set_lan_iface_index(0);
                choose_interface(w, 0);
            }
        }
        Err(e) => {
            w.set_lan_status(format!("Couldn't read the network interfaces: {e}").into());
            STATE.with_borrow_mut(|st| st.ifaces_asked = false);
        }
    }
}

/// Fill From and To with the chosen interface's subnet.
fn choose_interface(w: &MainWindow, i: i32) {
    let range = STATE.with_borrow(|st| {
        let iface = st.ifaces.get(i.max(0) as usize)?;
        let (ip, mask) = lanscan::ipv4_of(iface)?;
        Some(lanscan::default_range(ip, mask))
    });
    if let Some((from, to)) = range {
        w.set_lan_from(from.to_string().into());
        w.set_lan_to(to.to_string().into());
    }
}

fn start_scan(w: &MainWindow) {
    if STATE.with_borrow(|st| st.scanning) {
        return;
    }
    let Some(iface) = STATE.with_borrow(|st| {
        st.ifaces
            .get(w.get_lan_iface_index().max(0) as usize)
            .cloned()
    }) else {
        return;
    };
    let (from, to) = match lanscan::parse_range(&w.get_lan_from(), &w.get_lan_to()) {
        Ok(r) => r,
        Err(e) => {
            w.set_lan_status(e.into());
            return;
        }
    };
    STATE.with_borrow_mut(|st| {
        st.scanning = true;
        st.hosts.clear();
    });
    w.set_lan_scanning(true);
    w.set_lan_range_text(format!("Scan from {from} to {to}").into());
    w.set_lan_status("Starting the scan…".into());
    show(w);
    let weak = w.as_weak();
    std::thread::spawn(move || {
        let cfg = ScanConfig { iface, from, to };
        let progress = weak.clone();
        let note = lanscan::scan(&cfg, |hosts, status| {
            let (hosts, status) = (hosts.to_vec(), status.to_string());
            let _ = progress.upgrade_in_event_loop(move |w| {
                STATE.with_borrow_mut(|st| st.hosts = hosts);
                w.set_lan_status(status.into());
                show(&w);
            });
        });
        let _ = weak.upgrade_in_event_loop(move |w| {
            STATE.with_borrow_mut(|st| st.scanning = false);
            w.set_lan_scanning(false);
            w.set_lan_status(note.unwrap_or_default().into());
        });
    });
}

/// Click on a heading: ascending, then descending on the next click.
fn sort_by(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>, i: i32) {
    let changed = STATE.with_borrow_mut(|st| {
        let col = *st.order.get(i.max(0) as usize)?;
        let descending = matches!(st.sort, Some((c, false)) if c == col);
        st.sort = Some((col, descending));
        Some((col, descending))
    });
    if let Some((col, descending)) = changed {
        let mut c = ctrl.borrow_mut();
        c.settings.lan_sort = col.id().to_string();
        c.settings.lan_sort_descending = descending;
        let _ = c.settings.save();
        drop(c);
        show(w);
    }
}

/// The column a drop at `x` rem lands on.
fn column_at(order: &[Column], widths: &BTreeMap<String, f32>, x: f32) -> usize {
    let mut left = 0.0;
    for (i, c) in order.iter().enumerate() {
        left += widths
            .get(c.id())
            .copied()
            .unwrap_or_else(|| default_width(*c));
        if x < left {
            return i;
        }
    }
    order.len().saturating_sub(1)
}

/// A heading dragged from `from` and dropped at `x` rem.
fn move_column(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>, from: i32, x: f32) {
    let order = STATE.with_borrow_mut(|st| {
        let to = column_at(&st.order, &st.widths, x.max(0.0));
        let from = from.max(0) as usize;
        if from == to {
            return None;
        }
        lanscan::move_column(&mut st.order, from, to);
        Some(st.order.clone())
    });
    if let Some(order) = order {
        let mut c = ctrl.borrow_mut();
        c.settings.lan_columns = order.iter().map(|c| c.id().to_string()).collect();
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

fn ping_state(p: Ping) -> i32 {
    match p {
        Ping::Reply(ms) if ms < lanscan::SLOW_PING_MS => 1,
        Ping::Reply(_) => 2,
        Ping::NoReply => 3,
    }
}

/// Put the columns and the sorted rows on the page.
fn show(w: &MainWindow) {
    let (rows, total) = STATE.with_borrow_mut(|st| {
        if let Some((col, descending)) = st.sort {
            lanscan::sort(&mut st.hosts, col, descending);
        }
        let mut x = 0.0;
        let columns: Vec<LanColumn> = st
            .order
            .iter()
            .map(|&c| {
                let col = LanColumn {
                    title: c.title().into(),
                    x,
                    width: st.width(c),
                    sort: match st.sort {
                        Some((s, false)) if s == c => 1,
                        Some((s, true)) if s == c => 2,
                        _ => 0,
                    },
                    ping: c == Column::Ping,
                };
                x += st.width(c);
                col
            })
            .collect();
        let rows: Vec<LanRow> = st
            .hosts
            .iter()
            .map(|h| {
                let cells: Vec<SharedString> = st.order.iter().map(|c| c.text(h).into()).collect();
                LanRow {
                    cells: ModelRc::new(VecModel::from(cells)),
                    ping: ping_state(h.ping),
                }
            })
            .collect();
        crate::app::set_if_changed(&st.columns, columns);
        (rows, x)
    });
    w.set_lan_rows(ModelRc::new(VecModel::from(rows)));
    w.set_lan_table_width(total);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use slint::Model;
    use std::net::Ipv4Addr;

    fn host(last: u8, vendor: &str) -> Host {
        let mut h = Host {
            ipv4: Ipv4Addr::new(10, 0, 1, last),
            ipv6_local: None,
            mac: Some(format!("00:00:00:00:00:{last:02x}")),
            ping: Ping::Reply(last as f32),
            vendor: None,
            netbios: None,
            friendly: None,
            identification: None,
            dns_name: None,
            mdns_name: None,
        };
        if !vendor.is_empty() {
            h.vendor = Some(vendor.into());
        }
        h
    }

    fn column(w: &MainWindow, title: &str) -> Vec<String> {
        let cols = w.get_lan_columns();
        let i = (0..cols.row_count())
            .position(|i| cols.row_data(i).unwrap().title == title)
            .unwrap();
        let rows = w.get_lan_rows();
        (0..rows.row_count())
            .map(|r| {
                rows.row_data(r)
                    .unwrap()
                    .cells
                    .row_data(i)
                    .unwrap()
                    .to_string()
            })
            .collect()
    }

    /// Fill the table as a scan would, then sort and move columns.
    pub fn exercise(w: &MainWindow, ctrl: &Rc<RefCell<Controller>>) {
        STATE.with_borrow_mut(|st| {
            st.hosts = vec![host(30, "Apple"), host(2, "TP-Link"), host(150, "")];
            st.hosts[2].ping = Ping::NoReply;
        });
        show(w);
        assert_eq!(
            column(w, "IPv4 Address"),
            ["10.0.1.2", "10.0.1.30", "10.0.1.150"]
        );
        assert_eq!(
            w.get_lan_rows().row_data(2).unwrap().ping,
            3,
            "no reply: red"
        );
        assert_eq!(w.get_lan_rows().row_data(1).unwrap().ping, 1);
        assert!((w.get_lan_table_width() - 105.0).abs() < 0.01);

        let vendor = Column::ALL
            .iter()
            .position(|c| *c == Column::Vendor)
            .unwrap() as i32;
        w.invoke_lan_sort(vendor);
        assert_eq!(column(w, "Vendor"), ["Apple", "TP-Link", ""]);
        assert_eq!(
            w.get_lan_columns().row_data(vendor as usize).unwrap().sort,
            1
        );
        w.invoke_lan_sort(vendor);
        assert_eq!(
            column(w, "Vendor"),
            ["TP-Link", "Apple", ""],
            "again: descending"
        );
        assert_eq!(
            w.get_lan_columns().row_data(vendor as usize).unwrap().sort,
            2
        );
        assert_eq!(ctrl.borrow().settings.lan_sort, "vendor");
        assert!(ctrl.borrow().settings.lan_sort_descending);

        // Drag IPv4 (first) onto the third column (MAC starts at 23 rem).
        w.invoke_lan_move_column(0, 25.0);
        let titles: Vec<String> = (0..3)
            .map(|i| w.get_lan_columns().row_data(i).unwrap().title.to_string())
            .collect();
        assert_eq!(titles, ["IPv6 Local", "MAC Address", "IPv4 Address"]);
        assert_eq!(
            column(w, "IPv4 Address")[0],
            "10.0.1.2",
            "cells follow their column"
        );
        assert_eq!(
            &ctrl.borrow().settings.lan_columns[..3],
            ["ipv6", "mac", "ipv4"]
        );
        let saved = std::fs::read_to_string(crate::license_mgr::Settings::path()).unwrap();
        assert!(saved.contains("\"lan_sort\": \"vendor\""), "{saved}");

        w.invoke_lan_clear();
        assert_eq!(w.get_lan_rows().row_count(), 0);
    }

    #[test]
    fn a_drop_lands_on_the_column_under_it() {
        let order = Column::ALL.to_vec();
        let none = BTreeMap::new();
        assert_eq!(column_at(&order, &none, 0.0), 0);
        assert_eq!(column_at(&order, &none, 7.9), 0);
        assert_eq!(column_at(&order, &none, 8.1), 1);
        assert_eq!(column_at(&order, &none, 999.0), order.len() - 1);
        let wide = BTreeMap::from([("ipv4".to_string(), 20.0)]);
        assert_eq!(
            column_at(&order, &wide, 15.0),
            0,
            "a widened column is wider"
        );
    }

    #[test]
    fn interface_labels_name_the_service_and_address() {
        let i = Iface {
            name: "en0".into(),
            title: Some("Wi-Fi".into()),
            ipv4: vec!["10.0.1.66".into()],
            ..Default::default()
        };
        assert_eq!(label(&i), "Wi-Fi (en0) 10.0.1.66");
        assert_eq!(ping_state(Ping::Reply(250.0)), 2, "slow: yellow");
    }
}
