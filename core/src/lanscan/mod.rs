//! The Network page's LAN scan: which devices answer on an address range
//! of one interface, and what each one is.
//!
//! [`scan`] runs in stages and reports the table after each, so the page
//! fills in as it goes: ping every address, read the neighbor tables (MAC
//! and IPv6 link-local addresses, and hosts that answer ARP but not ping),
//! then ask the hosts found for their names and identities over NetBIOS,
//! mDNS, SSDP and DNS, all at once.

pub mod dns;
pub mod probes;

use std::cmp::Ordering;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::mpsc;

use crate::info::Iface;

/// The most addresses one scan covers (a /22).
pub const MAX_ADDRESSES: u32 = 1024;
/// Pings in flight at once.
const PING_THREADS: usize = 96;
/// Round trips at or above this are shown as slow (yellow).
pub const SLOW_PING_MS: f32 = 100.0;

/// How a host answered ping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Ping {
    /// Replied, in this many milliseconds.
    Reply(f32),
    /// Seen in the neighbor table, but didn't answer.
    NoReply,
}

/// One device on the LAN.
#[derive(Debug, Clone, PartialEq)]
pub struct Host {
    pub ipv4: Ipv4Addr,
    pub ipv6_local: Option<String>,
    pub mac: Option<String>,
    pub ping: Ping,
    pub vendor: Option<String>,
    /// NetBIOS computer name.
    pub netbios: Option<String>,
    /// A name its owner gave it, from mDNS (`Bedroom Apple TV`).
    pub friendly: Option<String>,
    /// What it is: an NDI source name, a model, a UPnP friendly name.
    pub identification: Option<String>,
    pub dns_name: Option<String>,
    pub mdns_name: Option<String>,
}

impl Host {
    fn new(ipv4: Ipv4Addr, ping: Ping) -> Self {
        Self {
            ipv4,
            ipv6_local: None,
            mac: None,
            ping,
            vendor: None,
            netbios: None,
            friendly: None,
            identification: None,
            dns_name: None,
            mdns_name: None,
        }
    }

    /// The best name: NetBIOS, then the name its owner gave it, then mDNS,
    /// then DNS.
    pub fn hostname(&self) -> Option<&str> {
        self.netbios
            .as_deref()
            .or(self.friendly.as_deref())
            .or(self.mdns_name.as_deref())
            .or(self.dns_name.as_deref())
    }
}

/// The table's columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    Ipv4,
    Ipv6,
    Mac,
    Hostname,
    Ping,
    Vendor,
    Identification,
    Dns,
    Mdns,
}

impl Column {
    /// In the order a new table shows them.
    pub const ALL: [Column; 9] = [
        Column::Ipv4,
        Column::Ipv6,
        Column::Mac,
        Column::Hostname,
        Column::Ping,
        Column::Vendor,
        Column::Identification,
        Column::Dns,
        Column::Mdns,
    ];

    /// The name saved in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Column::Ipv4 => "ipv4",
            Column::Ipv6 => "ipv6",
            Column::Mac => "mac",
            Column::Hostname => "hostname",
            Column::Ping => "ping",
            Column::Vendor => "vendor",
            Column::Identification => "identification",
            Column::Dns => "dns",
            Column::Mdns => "mdns",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }

    pub fn title(self) -> &'static str {
        match self {
            Column::Ipv4 => "IPv4 Address",
            Column::Ipv6 => "IPv6 Local",
            Column::Mac => "MAC Address",
            Column::Hostname => "Hostname",
            Column::Ping => "Ping",
            Column::Vendor => "Vendor",
            Column::Identification => "Identification",
            Column::Dns => "DNS Name",
            Column::Mdns => "mDNS Name",
        }
    }

    /// The text of this column for `h` (empty for Ping, drawn as a dot).
    pub fn text(self, h: &Host) -> String {
        let s = |v: &Option<String>| v.clone().unwrap_or_default();
        match self {
            Column::Ipv4 => h.ipv4.to_string(),
            Column::Ipv6 => s(&h.ipv6_local),
            Column::Mac => s(&h.mac),
            Column::Hostname => h.hostname().unwrap_or_default().to_string(),
            Column::Ping => String::new(),
            Column::Vendor => s(&h.vendor),
            Column::Identification => s(&h.identification),
            Column::Dns => s(&h.dns_name),
            Column::Mdns => s(&h.mdns_name),
        }
    }

    /// How `a` and `b` compare in this column, ascending. Addresses sort by
    /// number, ping by time with no reply last, text case-blind with empty
    /// cells last.
    pub fn compare(self, a: &Host, b: &Host) -> Ordering {
        match self {
            Column::Ipv4 => a.ipv4.cmp(&b.ipv4),
            Column::Ping => {
                let ms = |h: &Host| match h.ping {
                    Ping::Reply(t) => t,
                    Ping::NoReply => f32::INFINITY,
                };
                ms(a).total_cmp(&ms(b))
            }
            _ => {
                let (x, y) = (self.text(a).to_lowercase(), self.text(b).to_lowercase());
                match (x.is_empty(), y.is_empty()) {
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    _ => x.cmp(&y),
                }
            }
        }
        .then_with(|| a.ipv4.cmp(&b.ipv4))
    }
}

/// The saved column order: known ids in their saved order, then any
/// column the settings don't have (from a newer version, or hand-edited).
pub fn column_order(saved: &[String]) -> Vec<Column> {
    let mut out: Vec<Column> = Vec::new();
    for c in saved.iter().filter_map(|id| Column::from_id(id)) {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    for c in Column::ALL {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// Sort hosts by `column`, descending if asked. Empty cells stay last
/// either way.
pub fn sort(hosts: &mut [Host], column: Column, descending: bool) {
    hosts.sort_by(|a, b| {
        let empty = |h: &Host| {
            column != Column::Ipv4 && column != Column::Ping && column.text(h).is_empty()
        };
        match (empty(a), empty(b)) {
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            _ => {}
        }
        let o = column.compare(a, b);
        if descending {
            o.reverse()
        } else {
            o
        }
    });
}

/// Move the column at `from` to position `to`.
pub fn move_column(order: &mut Vec<Column>, from: usize, to: usize) {
    if from < order.len() && to < order.len() && from != to {
        let c = order.remove(from);
        order.insert(to, c);
    }
}

// ---------------------------------------------------------------------------
// Ranges
// ---------------------------------------------------------------------------

/// An interface's first IPv4 address and its mask.
pub fn ipv4_of(iface: &Iface) -> Option<(Ipv4Addr, Ipv4Addr)> {
    let ip = iface.ipv4.first()?.parse().ok()?;
    let mask = iface
        .masks
        .first()
        .and_then(|m| m.parse().ok())
        .unwrap_or(Ipv4Addr::new(255, 255, 255, 0));
    Some((ip, mask))
}

/// The range a new scan of this interface covers: its subnet without the
/// network and broadcast addresses, or the /24 around its address when the
/// subnet is larger than that.
pub fn default_range(ip: Ipv4Addr, mask: Ipv4Addr) -> (Ipv4Addr, Ipv4Addr) {
    let (ip, mut mask) = (u32::from(ip), u32::from(mask));
    if mask < 0xFFFF_FF00 {
        mask = 0xFFFF_FF00;
    }
    let net = ip & mask;
    let bcast = net | !mask;
    if bcast - net < 2 {
        // /31 and /32: every address is a host.
        return (Ipv4Addr::from(net), Ipv4Addr::from(bcast));
    }
    (Ipv4Addr::from(net + 1), Ipv4Addr::from(bcast - 1))
}

/// Check a From/To pair typed by the user.
pub fn parse_range(from: &str, to: &str) -> Result<(Ipv4Addr, Ipv4Addr), String> {
    let a: Ipv4Addr = from
        .trim()
        .parse()
        .map_err(|_| format!("\"{}\" is not an IPv4 address", from.trim()))?;
    let b: Ipv4Addr = to
        .trim()
        .parse()
        .map_err(|_| format!("\"{}\" is not an IPv4 address", to.trim()))?;
    let (x, y) = (u32::from(a), u32::from(b));
    if y < x {
        return Err("The To address comes before the From address".into());
    }
    if y - x >= MAX_ADDRESSES {
        return Err(format!("A scan covers at most {MAX_ADDRESSES} addresses"));
    }
    Ok((a, b))
}

// ---------------------------------------------------------------------------
// The scan
// ---------------------------------------------------------------------------

/// What one scan covers.
#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub iface: Iface,
    pub from: Ipv4Addr,
    pub to: Ipv4Addr,
}

/// Copy what the neighbor tables know onto the hosts, adding the hosts
/// that are in the range but didn't answer ping.
pub fn merge_neighbors(
    hosts: &mut Vec<Host>,
    n: &probes::Neighbors,
    (from, to): (Ipv4Addr, Ipv4Addr),
) {
    for (ip, mac) in &n.v4 {
        if *ip < from || *ip > to {
            continue;
        }
        match hosts.iter_mut().find(|h| h.ipv4 == *ip) {
            Some(h) => h.mac = Some(mac.clone()),
            None => {
                let mut h = Host::new(*ip, Ping::NoReply);
                h.mac = Some(mac.clone());
                hosts.push(h);
            }
        }
    }
    for h in hosts.iter_mut() {
        if let Some(mac) = &h.mac {
            if let Some((_, v6)) = n.v6_local.iter().find(|(m, _)| m == mac) {
                h.ipv6_local = Some(v6.clone());
            }
            h.vendor = probes::vendor(mac);
        }
    }
}

/// Copy the names and identities the probes found onto the hosts.
pub fn merge_names(
    hosts: &mut [Host],
    netbios: &HashMap<Ipv4Addr, String>,
    mdns: &HashMap<Ipv4Addr, probes::MdnsHost>,
    upnp: &HashMap<Ipv4Addr, String>,
    rdns: &HashMap<Ipv4Addr, String>,
) {
    let clean = |s: &str| s.trim_end_matches('.').to_string();
    for h in hosts {
        h.netbios = netbios.get(&h.ipv4).cloned();
        h.dns_name = rdns.get(&h.ipv4).map(|s| clean(s));
        let m = mdns.get(&h.ipv4);
        h.mdns_name = m.and_then(|m| m.name.as_deref()).map(clean);
        h.friendly = m.and_then(|m| m.friendly.clone());
        // An NDI source name beats everything; then a model from mDNS;
        // then what UPnP says; then the lesser mDNS hints.
        let mdns_id = m.and_then(|m| m.id.clone());
        h.identification = match (mdns_id, upnp.get(&h.ipv4)) {
            (Some((r, id)), _) if r >= probes::Rank::Model => Some(id),
            (_, Some(u)) => Some(u.clone()),
            (Some((_, id)), None) => Some(id),
            (None, None) => None,
        };
    }
}

/// Scan `cfg`'s range. `update` is called with the table so far and a
/// line saying what is happening, after each stage; the last call has an
/// empty line. Returns a note for the user when part of the table could
/// not be filled in.
pub fn scan(cfg: &ScanConfig, mut update: impl FnMut(&[Host], &str)) -> Option<String> {
    let Some((source, _)) = ipv4_of(&cfg.iface) else {
        update(&[], "");
        return Some("This interface has no IPv4 address.".into());
    };
    let iface = cfg.iface.name.clone();
    let (lo, hi) = (u32::from(cfg.from), u32::from(cfg.to));
    let total = (hi - lo + 1) as usize;
    let mut hosts: Vec<Host> = Vec::new();

    // 1. Ping every address, a batch of threads at a time.
    let (tx, rx) = mpsc::channel();
    let addrs: Vec<Ipv4Addr> = (lo..=hi).map(Ipv4Addr::from).collect();
    let mut done = 0;
    for batch in addrs.chunks(PING_THREADS) {
        std::thread::scope(|s| {
            for &ip in batch {
                let tx = tx.clone();
                let iface = iface.as_str();
                s.spawn(move || {
                    let _ = tx.send((ip, probes::ping(ip, iface, source)));
                });
            }
        });
        done += batch.len();
        while let Ok((ip, r)) = rx.try_recv() {
            if let Some(ms) = r {
                hosts.push(Host::new(ip, Ping::Reply(ms)));
            }
        }
        hosts.sort_by_key(|h| h.ipv4);
        update(&hosts, &format!("Pinging… {done} of {total}"));
    }

    // 2. The neighbor tables, now full from the pings.
    update(&hosts, "Reading the neighbor tables…");
    let neighbors = probes::neighbors(&iface);
    let others_answered = hosts.iter().any(|h| h.ipv4 != source);
    let note = (neighbors.v4.is_empty() && others_answered).then(hidden_neighbors_note);
    merge_neighbors(&mut hosts, &neighbors, (cfg.from, cfg.to));
    // This machine isn't in its own neighbor table.
    if let Some(me) = hosts.iter_mut().find(|h| h.ipv4 == source) {
        me.mac = cfg.iface.mac.clone();
        me.vendor = me.mac.as_deref().and_then(probes::vendor);
        me.ipv6_local = cfg
            .iface
            .ipv6
            .iter()
            .find(|a| a.to_ascii_lowercase().starts_with("fe80"))
            .map(|a| a.split('/').next().unwrap_or(a).to_string());
    }
    hosts.sort_by_key(|h| h.ipv4);
    update(&hosts, "Asking the devices for their names…");

    // 3. Names and identities, all probes at once.
    let live: Vec<Ipv4Addr> = hosts.iter().map(|h| h.ipv4).collect();
    let dns_server = cfg
        .iface
        .dns
        .iter()
        .find_map(|d| d.parse::<Ipv4Addr>().ok());
    let (netbios, mdns, upnp, rdns) = std::thread::scope(|s| {
        let nb = s.spawn(|| probes::netbios(&live, source));
        let md = s.spawn(|| probes::mdns(&live, source));
        let up = s.spawn(|| probes::ssdp(&live, source));
        let rd = s.spawn(|| match dns_server {
            Some(server) => probes::reverse_dns(&live, server, source),
            None => HashMap::new(),
        });
        (
            nb.join().unwrap_or_default(),
            md.join().unwrap_or_default(),
            up.join().unwrap_or_default(),
            rd.join().unwrap_or_default(),
        )
    });
    merge_names(&mut hosts, &netbios, &mdns, &upnp, &rdns);
    update(&hosts, "");
    note
}

/// Why the neighbor table came back empty although devices answered.
fn hidden_neighbors_note() -> String {
    if cfg!(target_os = "macos") {
        "MAC addresses are hidden: allow ManxMonitor under System Settings › \
         Privacy & Security › Local Network."
            .into()
    } else {
        "The neighbor table could not be read, so MAC addresses are missing.".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(ip: u8, ping: Ping) -> Host {
        Host::new(Ipv4Addr::new(10, 0, 1, ip), ping)
    }

    #[test]
    fn ranges_default_to_the_subnet_and_are_checked() {
        let ip = Ipv4Addr::new(10, 0, 1, 50);
        let m24 = Ipv4Addr::new(255, 255, 255, 0);
        assert_eq!(
            default_range(ip, m24),
            (Ipv4Addr::new(10, 0, 1, 1), Ipv4Addr::new(10, 0, 1, 254))
        );
        let m16 = Ipv4Addr::new(255, 255, 0, 0);
        assert_eq!(
            default_range(ip, m16).1,
            Ipv4Addr::new(10, 0, 1, 254),
            "the /24 around it"
        );
        let m25 = Ipv4Addr::new(255, 255, 255, 128);
        assert_eq!(
            default_range(ip, m25),
            (Ipv4Addr::new(10, 0, 1, 1), Ipv4Addr::new(10, 0, 1, 126))
        );

        assert_eq!(
            parse_range(" 10.0.1.1", "10.0.1.254 "),
            Ok((Ipv4Addr::new(10, 0, 1, 1), Ipv4Addr::new(10, 0, 1, 254)))
        );
        assert!(parse_range("10.0.1.9", "10.0.1.1")
            .unwrap_err()
            .contains("before"));
        assert!(parse_range("10.0.0.0", "10.0.255.255")
            .unwrap_err()
            .contains("1024"));
        assert!(parse_range("10.0.1", "10.0.1.9")
            .unwrap_err()
            .contains("not an IPv4"));
    }

    #[test]
    fn columns_sort_both_ways_with_empty_cells_last() {
        let mut a = host(20, Ping::Reply(5.0));
        a.vendor = Some("apple, Inc.".into());
        let mut b = host(3, Ping::NoReply);
        b.vendor = Some("TP-Link".into());
        let c = host(100, Ping::Reply(0.3));
        let mut hosts = vec![a, b, c];
        let ips = |h: &[Host]| h.iter().map(|h| h.ipv4.octets()[3]).collect::<Vec<_>>();
        sort(&mut hosts, Column::Ipv4, false);
        assert_eq!(ips(&hosts), [3, 20, 100], "by number, not text");
        sort(&mut hosts, Column::Ipv4, true);
        assert_eq!(ips(&hosts), [100, 20, 3]);
        sort(&mut hosts, Column::Vendor, false);
        assert_eq!(ips(&hosts), [20, 3, 100], "case-blind; no vendor last");
        sort(&mut hosts, Column::Vendor, true);
        assert_eq!(ips(&hosts), [3, 20, 100], "no vendor still last");
        sort(&mut hosts, Column::Ping, false);
        assert_eq!(ips(&hosts), [100, 20, 3], "fastest first, no reply last");
    }

    #[test]
    fn column_order_is_saved_by_id_and_kept_whole() {
        let saved: Vec<String> = ["mac", "ipv4", "bogus", "mac"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let order = column_order(&saved);
        assert_eq!(&order[..2], &[Column::Mac, Column::Ipv4]);
        assert_eq!(
            order.len(),
            Column::ALL.len(),
            "missing ones added, unknown dropped"
        );
        let mut o = Column::ALL.to_vec();
        move_column(&mut o, 0, 3);
        assert_eq!(
            &o[..4],
            &[Column::Ipv6, Column::Mac, Column::Hostname, Column::Ipv4]
        );
        move_column(&mut o, 9, 0);
        assert_eq!(o.len(), 9, "out of range: nothing moves");
        assert_eq!(
            Column::from_id("identification"),
            Some(Column::Identification)
        );
    }

    #[test]
    fn neighbors_and_names_merge_onto_hosts() {
        let mut hosts = vec![host(1, Ping::Reply(1.0)), host(250, Ping::Reply(1.0))];
        let n = probes::Neighbors {
            v4: vec![
                (Ipv4Addr::new(10, 0, 1, 1), "00:00:00:aa:bb:cc".into()),
                (Ipv4Addr::new(10, 0, 1, 7), "5a:00:00:aa:bb:cc".into()),
                (Ipv4Addr::new(10, 0, 2, 1), "00:00:00:aa:bb:dd".into()),
            ],
            v6_local: vec![("00:00:00:aa:bb:cc".into(), "fe80::1".into())],
        };
        let range = (Ipv4Addr::new(10, 0, 1, 1), Ipv4Addr::new(10, 0, 1, 254));
        merge_neighbors(&mut hosts, &n, range);
        assert_eq!(hosts.len(), 3, "10.0.1.7 added, 10.0.2.1 out of range");
        assert_eq!(hosts[0].ipv6_local.as_deref(), Some("fe80::1"));
        assert_eq!(hosts[0].vendor.as_deref(), Some("XEROX CORPORATION"));
        assert_eq!(hosts[2].ping, Ping::NoReply);

        let ip = |d| Ipv4Addr::new(10, 0, 1, d);
        let netbios = HashMap::from([(ip(250), "NAS".to_string())]);
        let mdns = HashMap::from([
            (
                ip(1),
                probes::MdnsHost {
                    name: Some("router.local.".into()),
                    friendly: None,
                    id: Some((probes::Rank::Printer, "LaserJet".into())),
                },
            ),
            (
                ip(7),
                probes::MdnsHost {
                    name: None,
                    friendly: Some("Bedroom Apple TV".into()),
                    id: Some((probes::Rank::Model, "Apple TV 4K".into())),
                },
            ),
        ]);
        let upnp = HashMap::from([
            (ip(1), "deco BE25".to_string()),
            (ip(7), "Ignored".to_string()),
        ]);
        let rdns = HashMap::from([(ip(1), "router.lan.".to_string())]);
        merge_names(&mut hosts, &netbios, &mdns, &upnp, &rdns);
        assert_eq!(hosts[0].mdns_name.as_deref(), Some("router.local"));
        assert_eq!(hosts[0].dns_name.as_deref(), Some("router.lan"));
        assert_eq!(
            hosts[0].identification.as_deref(),
            Some("deco BE25"),
            "UPnP beats a printer hint"
        );
        assert_eq!(hosts[0].hostname(), Some("router.local"));
        assert_eq!(hosts[1].hostname(), Some("NAS"));
        assert_eq!(
            hosts[2].identification.as_deref(),
            Some("Apple TV 4K"),
            "a model beats UPnP"
        );
        assert_eq!(hosts[2].hostname(), Some("Bedroom Apple TV"));
    }
}
