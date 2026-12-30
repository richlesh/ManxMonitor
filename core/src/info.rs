//! The System Info page: what the machine is made of and runs, as a tree of
//! labelled values grouped into sections ("Hardware Overview", "USB", ...).
//!
//! Each OS has its own list of [`Section`]s and its own way to fill one in
//! ([`load`]): `system_profiler` on macOS, `/sys`, `/proc` and a few
//! standard tools on Linux, and CIM classes through PowerShell on Windows.
//! Most of them produce JSON, which [`from_json`] turns into [`Node`]s with
//! readable labels. [`Tree`] keeps which groups are open and lists the rows
//! the page shows.

use std::collections::HashSet;

use serde_json::Value;

/// One line of the tree: a label and a value, or a group of more lines.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Node {
    pub label: String,
    pub value: String,
    pub children: Vec<Node>,
}

impl Node {
    pub fn leaf(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            children: Vec::new(),
        }
    }

    pub fn group(label: impl Into<String>, children: Vec<Node>) -> Self {
        Self {
            label: label.into(),
            value: String::new(),
            children,
        }
    }
}

/// One entry in the System Info list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Section {
    /// What [`load`] is given; the OS's own name for the data.
    pub id: &'static str,
    pub title: &'static str,
    /// "Hardware", "Network" or "Software".
    pub group: &'static str,
}

const fn s(group: &'static str, title: &'static str, id: &'static str) -> Section {
    Section { id, title, group }
}

/// The sections this OS can show, in the order they are listed: by group,
/// each group's overview first and the rest alphabetically.
pub fn sections() -> Vec<Section> {
    sorted(os::SECTIONS)
}

fn sorted(list: &[Section]) -> Vec<Section> {
    let mut groups: Vec<&str> = Vec::new();
    for s in list {
        if !groups.contains(&s.group) {
            groups.push(s.group);
        }
    }
    let mut out = Vec::with_capacity(list.len());
    for g in groups {
        let mut items: Vec<Section> = list.iter().filter(|s| s.group == g).copied().collect();
        items.sort_by_key(|s| (!s.title.ends_with("Overview"), s.title.to_lowercase()));
        out.extend(items);
    }
    out
}

/// The interfaces that are up and have an address (the Network Overview's
/// list). Runs a few tools, so call it off the UI thread.
pub fn active_interfaces() -> Result<Vec<Iface>, String> {
    os::interfaces()
}

/// The id of the Network Overview section, the same on every OS.
pub const NETWORK_OVERVIEW: &str = "network-overview";

/// Read one section. Slow sections (installed apps, fonts, logs) can take
/// several seconds, so call this off the UI thread.
pub fn load(id: &str) -> Result<Vec<Node>, String> {
    if id == NETWORK_OVERVIEW {
        return os::interfaces().map(|ifs| iface_nodes(&ifs));
    }
    os::load(id)
}

// ---------------------------------------------------------------------------
// Network Overview
// ---------------------------------------------------------------------------

/// One active network interface, as the Network Overview shows it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Iface {
    /// The OS's name (`en0`, `eth0`, `Ethernet 2`).
    pub name: String,
    /// What the user calls it (`Wi-Fi`), when the OS says.
    pub title: Option<String>,
    pub ipv4: Vec<String>,
    /// One per IPv4 address, dotted (`255.255.255.0`).
    pub masks: Vec<String>,
    /// With `/prefix`.
    pub ipv6: Vec<String>,
    pub routers: Vec<String>,
    pub dns: Vec<String>,
    pub dhcp_client_id: Option<String>,
    pub mac: Option<String>,
    pub speed: Option<String>,
    pub duplex: Option<String>,
    pub mtu: Option<u64>,
}

impl Iface {
    /// Has an address worth showing: IPv4, or IPv6 beyond link-local.
    pub fn has_address(&self) -> bool {
        !self.ipv4.is_empty() || self.ipv6.iter().any(|a| !is_link_local(a))
    }
}

fn is_link_local(v6: &str) -> bool {
    v6.to_ascii_lowercase().starts_with("fe80")
}

/// A prefix length as a dotted IPv4 mask: 24 is `255.255.255.0`.
pub fn mask_of_prefix(prefix: u32) -> String {
    let bits: u32 = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - prefix.min(32))
    };
    std::net::Ipv4Addr::from(bits).to_string()
}

/// One leaf, or a numbered group when there are several values.
fn one_or_many(out: &mut Vec<Node>, single: &str, plural: &str, values: &[String]) {
    match values {
        [] => {}
        [one] => out.push(Node::leaf(single, one.clone())),
        many => out.push(Node::group(
            plural,
            many.iter()
                .enumerate()
                .map(|(i, v)| Node::leaf(format!("{single} {}", i + 1), v.clone()))
                .collect(),
        )),
    }
}

/// The interfaces as tree nodes, one group each.
pub fn iface_nodes(ifs: &[Iface]) -> Vec<Node> {
    ifs.iter()
        .map(|i| {
            let mut c = Vec::new();
            one_or_many(&mut c, "IPv4 Address", "IPv4 Addresses", &i.ipv4);
            let mut masks = i.masks.clone();
            masks.dedup();
            one_or_many(&mut c, "Subnet Mask", "Subnet Masks", &masks);
            // Global addresses first; link-local last and marked.
            let mut v6: Vec<String> = i
                .ipv6
                .iter()
                .filter(|a| !is_link_local(a))
                .cloned()
                .collect();
            v6.extend(
                i.ipv6
                    .iter()
                    .filter(|a| is_link_local(a))
                    .map(|a| format!("{a} (link-local)")),
            );
            one_or_many(&mut c, "IPv6 Address", "IPv6 Addresses", &v6);
            one_or_many(&mut c, "Router", "Routers", &i.routers);
            if !i.dns.is_empty() {
                c.push(Node::leaf("DNS Servers", i.dns.join(", ")));
            }
            let optional = [
                ("DHCP Client ID", &i.dhcp_client_id),
                ("MAC Address", &i.mac),
                ("Speed", &i.speed),
                ("Duplex", &i.duplex),
            ];
            for (label, v) in optional {
                if let Some(v) = v.as_ref().filter(|v| !v.trim().is_empty()) {
                    c.push(Node::leaf(label, v.trim()));
                }
            }
            if let Some(m) = i.mtu {
                c.push(Node::leaf("MTU", m.to_string()));
            }
            let label = match &i.title {
                Some(t) if t != &i.name => format!("{t} ({})", i.name),
                _ => i.name.clone(),
            };
            Node::group(label, c)
        })
        .collect()
}

/// A link speed in Mb/s as `100 Mb/s`, `2.5 Gb/s`.
fn rate(mbps: f64) -> String {
    if mbps >= 1000.0 {
        let g = mbps / 1000.0;
        if g.fract() == 0.0 {
            format!("{g:.0} Gb/s")
        } else {
            format!("{g} Gb/s")
        }
    } else {
        format!("{mbps:.0} Mb/s")
    }
}

/// Parsers for the macOS tools, kept here so they are tested on every OS.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
mod mac_net {
    use super::*;

    /// `ifconfig`: every interface but loopback, and whether it says
    /// `status: active`.
    pub fn ifconfig(text: &str) -> Vec<(Iface, bool)> {
        let mut out: Vec<(Iface, bool, bool)> = Vec::new(); // iface, active, loopback
        for line in text.lines() {
            if !line.starts_with(['\t', ' ']) && line.contains(": flags=") {
                let name = line.split(':').next().unwrap_or("").to_string();
                let loopback = line.contains("LOOPBACK");
                let mtu = line
                    .split_whitespace()
                    .skip_while(|w| *w != "mtu")
                    .nth(1)
                    .and_then(|m| m.parse().ok());
                let iface = Iface {
                    name,
                    mtu,
                    ..Default::default()
                };
                out.push((iface, false, loopback));
                continue;
            }
            let Some((i, active, _)) = out.last_mut() else {
                continue;
            };
            let w: Vec<&str> = line.split_whitespace().collect();
            match w.as_slice() {
                ["ether", mac, ..] => i.mac = Some(mac.to_string()),
                ["inet", addr, "netmask", mask, ..] => {
                    i.ipv4.push(addr.to_string());
                    let hex = mask.trim_start_matches("0x");
                    let bits = u32::from_str_radix(hex, 16).unwrap_or(0);
                    i.masks.push(std::net::Ipv4Addr::from(bits).to_string());
                }
                ["inet6", addr, "prefixlen", p, ..] => {
                    let addr = addr.split('%').next().unwrap_or(addr);
                    i.ipv6.push(format!("{addr}/{p}"));
                }
                ["status:", st] => *active = *st == "active",
                ["media:", ..] => {
                    let (speed, duplex) = media(line);
                    i.speed = speed;
                    i.duplex = duplex;
                }
                _ => {}
            }
        }
        out.into_iter()
            .filter(|(_, _, lo)| !lo)
            .map(|(i, a, _)| (i, a))
            .collect()
    }

    /// `media: autoselect (10Gbase-T <full-duplex>)` is ("10 Gb/s", "Full").
    pub fn media(line: &str) -> (Option<String>, Option<String>) {
        let duplex = if line.contains("full-duplex") {
            Some("Full".to_string())
        } else if line.contains("half-duplex") {
            Some("Half".to_string())
        } else {
            None
        };
        // The media in use is in parentheses; without them only the chosen
        // setting is known (Wi-Fi), which has no speed.
        let in_use = line.split_once('(').map(|(_, r)| r).unwrap_or("");
        let word = in_use.split([' ', ')', '<']).next().unwrap_or("");
        (speed_of(word), duplex)
    }

    /// `10Gbase-T` is 10 Gb/s, `1000baseT` 1 Gb/s, `100baseTX` 100 Mb/s.
    pub fn speed_of(word: &str) -> Option<String> {
        let lower = word.to_ascii_lowercase();
        let (num, _) = lower.split_once("base")?;
        let mbps = match num.strip_suffix('g') {
            Some(g) => g.parse::<f64>().ok()? * 1000.0,
            None => num.parse::<f64>().ok()?,
        };
        Some(rate(mbps))
    }

    /// `netstat -rn -f inet`: the default routers, by interface.
    pub fn routers(text: &str) -> Vec<(String, String)> {
        text.lines()
            .filter_map(|l| {
                let w: Vec<&str> = l.split_whitespace().collect();
                match w.as_slice() {
                    ["default", gw, _flags, netif, ..] if !gw.starts_with("link#") => {
                        Some((netif.to_string(), gw.to_string()))
                    }
                    _ => None,
                }
            })
            .collect()
    }

    /// `scutil --dns`, its scoped part: the name servers of each interface.
    pub fn dns(text: &str) -> Vec<(String, Vec<String>)> {
        let scoped = text
            .split_once("for scoped queries")
            .map(|(_, r)| r)
            .unwrap_or("");
        scoped
            .split("resolver #")
            .filter_map(|block| {
                let mut servers = Vec::new();
                let mut iface = None;
                for l in block.lines() {
                    let l = l.trim();
                    if l.starts_with("nameserver[") {
                        if let Some((_, v)) = l.split_once(':') {
                            servers.push(v.trim().to_string());
                        }
                    } else if l.starts_with("if_index") {
                        iface = l
                            .split_once('(')
                            .and_then(|(_, r)| r.split_once(')'))
                            .map(|(n, _)| n.to_string());
                    }
                }
                Some((iface?, servers)).filter(|(_, s)| !s.is_empty())
            })
            .collect()
    }

    /// `networksetup -listnetworkserviceorder`: the service name of each device.
    pub fn services(text: &str) -> Vec<(String, String)> {
        text.lines()
            .filter_map(|l| {
                let rest = l.trim().strip_prefix("(Hardware Port: ")?;
                let (port, dev) = rest.split_once(", Device: ")?;
                Some((dev.trim_end_matches(')').to_string(), port.to_string()))
            })
            .collect()
    }

    /// The placeholder macOS shows instead of a hidden MAC address.
    pub fn is_redacted(mac: &str) -> bool {
        mac == "02:00:00:00:00:00"
    }

    /// `networksetup -getmacaddress <dev>`:
    /// `Ethernet Address: f4:4d:ad:09:44:d5 (Device: en11)`.
    pub fn mac_address(text: &str) -> Option<String> {
        let rest = text
            .lines()
            .find_map(|l| l.strip_prefix("Ethernet Address:"))?;
        let mac = rest.split_whitespace().next()?;
        (mac.matches(':').count() == 5 && !is_redacted(mac)).then(|| mac.to_string())
    }

    /// `networksetup -getinfo <service>`: the DHCP Client ID, if one is set.
    pub fn client_id(text: &str) -> Option<String> {
        if !text.contains("DHCP Configuration") {
            return None;
        }
        text.lines()
            .find_map(|l| l.strip_prefix("Client ID:"))
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    }
}

/// The Windows script's output (see `os::interfaces` on Windows), parsed
/// here so it is tested on every OS.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn windows_ifaces(v: &Value) -> Vec<Iface> {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![v],
        _ => Vec::new(),
    };
    // PowerShell turns a one-item list into the item itself.
    let strings = |v: Option<&Value>| -> Vec<String> {
        let one = |x: &Value| match x {
            Value::String(s) if !s.is_empty() => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        };
        match v {
            Some(Value::Array(a)) => a.iter().filter_map(one).collect(),
            Some(x) => one(x).into_iter().collect(),
            None => Vec::new(),
        }
    };
    let text = |o: &Value, k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
    items
        .into_iter()
        .filter_map(|o| {
            let name = text(o, "Name")?;
            let v6 = strings(o.get("IPv6"));
            let p6 = strings(o.get("Prefix6"));
            // The registry keeps the client ID as bytes (REG_BINARY).
            let dhcp_client_id = match o.get("ClientId") {
                Some(Value::Array(b)) if !b.is_empty() => Some(
                    b.iter()
                        .filter_map(Value::as_u64)
                        .map(|x| format!("{x:02x}"))
                        .collect::<Vec<_>>()
                        .join(":"),
                ),
                Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
                _ => None,
            };
            Some(Iface {
                title: text(o, "Description"),
                ipv4: strings(o.get("IPv4")),
                masks: strings(o.get("Prefix4"))
                    .iter()
                    .filter_map(|p| p.parse().ok())
                    .map(mask_of_prefix)
                    .collect(),
                ipv6: v6
                    .iter()
                    .enumerate()
                    .map(|(i, a)| match p6.get(i) {
                        Some(p) => format!("{a}/{p}"),
                        None => a.clone(),
                    })
                    .collect(),
                routers: strings(o.get("Router")),
                dns: strings(o.get("Dns")),
                dhcp_client_id,
                mac: text(o, "Mac").map(|m| m.replace('-', ":").to_ascii_lowercase()),
                speed: text(o, "Speed").map(|s| s.replace("bps", "b/s")),
                duplex: o
                    .get("Duplex")
                    .and_then(Value::as_bool)
                    .map(|f| if f { "Full" } else { "Half" }.to_string()),
                mtu: o.get("Mtu").and_then(Value::as_u64),
                name,
            })
        })
        .collect()
}

/// Longest value kept, in characters; log files and the like are cut here.
const MAX_VALUE: usize = 400;

/// Keys whose words alone read badly, with the labels System Information uses.
const RENAMES: &[(&str, &str)] = &[
    ("chip_type", "Chip"),
    ("machine_model", "Model Identifier"),
    ("machine_name", "Model Name"),
    ("number_processors", "Total Number of Cores"),
    ("physical_memory", "Memory"),
    ("boot_rom_version", "System Firmware Version"),
    ("platform_UUID", "Hardware UUID"),
    ("os_version", "System Version"),
    ("uptime", "Time Since Boot"),
    ("spdisplays_ndrvs", "Displays"),
    ("spdisplays_mtlgpufamilysupport", "Metal Support"),
    ("sppci_cores", "Total Number of Cores"),
    ("sppci_model", "Chipset Model"),
    ("spbattery_information", "Battery Information"),
];

/// `system_profiler` and CIM key namespaces that say nothing to a reader.
fn is_namespace(segment: &str) -> bool {
    (segment.starts_with("sp") && segment.len() >= 5)
        || matches!(segment, "coreaudio" | "controller" | "device" | "attrib")
}

/// A key such as `coreaudio_device_srate`, `controller_firmwareVersion`
/// or `TotalPhysicalMemory` as a label: "Device Srate", "Firmware Version",
/// "Total Physical Memory".
pub fn pretty_key(key: &str) -> String {
    if let Some((_, label)) = RENAMES.iter().find(|(k, _)| *k == key) {
        return label.to_string();
    }
    let key = key.trim_start_matches('_');
    let mut parts: Vec<&str> = key.split(['_', '-']).filter(|p| !p.is_empty()).collect();
    // One namespace word at most: `coreaudio_device_srate` is "Device Srate".
    if parts.len() > 1 && is_namespace(parts[0]) {
        parts.remove(0);
    }
    words(&parts.join(" "))
}

/// Split camelCase, and capitalize words that are all lower case (`ID`,
/// `UUID` and `Wi-Fi` are left alone).
fn words(text: &str) -> String {
    let mut spaced = String::with_capacity(text.len() + 8);
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            // fooBar -> foo Bar; UUIDKey -> UUID Key; but IPv4 stays whole.
            let run_before = i >= 2 && chars[i - 2].is_uppercase();
            if prev.is_lowercase()
                || prev.is_ascii_digit()
                || (prev.is_uppercase() && next_lower && run_before)
            {
                spaced.push(' ');
            }
        }
        spaced.push(c);
    }
    spaced
        .split_whitespace()
        .map(|w| {
            if w.chars().all(|c| !c.is_uppercase()) {
                let mut cs = w.chars();
                cs.next()
                    .map(|f| f.to_uppercase().collect::<String>() + cs.as_str())
                    .unwrap_or_default()
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A value such as `spaudio_yes` or `activation_lock_enabled` in words
/// ("Yes", "Activation Lock Enabled"). Anything else is kept as is.
pub fn pretty_value(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "yes" | "true" => return "Yes".into(),
        "no" | "false" => return "No".into(),
        _ => {}
    }
    let looks_coded = value.contains('_')
        && value.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let v = if looks_coded {
        let mut parts: Vec<&str> = value.split('_').collect();
        while parts.len() > 1 && is_namespace(parts[0]) {
            parts.remove(0);
        }
        // `coreaudio_device_type_builtin` -> "Builtin"
        if parts.len() > 1 && parts[0] == "type" {
            parts.remove(0);
        }
        words(&parts.join(" ").replace('-', " "))
    } else {
        value.trim().to_string()
    };
    clip(&v)
}

fn clip(v: &str) -> String {
    let one_line = v.replace(['\r', '\n', '\t'], " ");
    match one_line.char_indices().nth(MAX_VALUE) {
        Some((i, _)) => format!("{}…", &one_line[..i]),
        None => one_line,
    }
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(pretty_value(s)),
        Value::Bool(b) => Some(if *b { "Yes" } else { "No" }.into()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The name an item gives itself (`_name`, or `Name`/`Caption` in CIM).
/// Coded names (`spbattery_information`) are put in words like keys.
fn own_name(map: &serde_json::Map<String, Value>) -> Option<String> {
    let n = ["_name", "Name", "Caption", "DeviceID", "name"]
        .iter()
        .find_map(|k| map.get(*k)?.as_str().filter(|s| !s.trim().is_empty()))?;
    let coded = !n.contains(' ') && n.contains('_') && n == n.to_lowercase();
    Some(if coded { pretty_key(n) } else { clip(n.trim()) })
}

/// The fields of an object as nodes, sorted as the source had them.
fn fields(map: &serde_json::Map<String, Value>) -> Vec<Node> {
    let mut out = Vec::new();
    for (k, v) in map {
        if matches!(k.as_str(), "_name" | "_items" | "_properties") {
            continue;
        }
        if let Some(n) = node(&pretty_key(k), v) {
            out.push(n);
        }
    }
    if let Some(Value::Array(items)) = map.get("_items") {
        out.extend(list("Item", items));
    }
    out
}

/// Array elements as nodes: named items become groups of their own,
/// one-key objects (`{"Mouse": {...}}`) are named by that key, and the rest
/// are numbered.
fn list(label: &str, items: &[Value]) -> Vec<Node> {
    let mut out: Vec<Node> = items
        .iter()
        .enumerate()
        .filter_map(|(i, v)| match v {
            Value::Object(m) if own_name(m).is_some() => {
                Some(Node::group(own_name(m).unwrap_or_default(), fields(m)))
            }
            Value::Object(m) if m.len() == 1 && m.values().all(Value::is_object) => {
                let (k, inner) = m.iter().next()?;
                Some(Node::group(
                    k.clone(),
                    inner.as_object().map(fields).unwrap_or_default(),
                ))
            }
            other => node(&format!("{label} {}", i + 1), other),
        })
        .collect();
    // Long lists of named things (apps, fonts, devices) read best sorted;
    // short ones keep the source's order (network services by priority).
    let numbered = |n: &Node| n.label.starts_with(&format!("{label} "));
    if out.len() > 10 && !out.iter().any(numbered) {
        out.sort_by_key(|n| n.label.to_lowercase());
    }
    out
}

fn node(label: &str, v: &Value) -> Option<Node> {
    match v {
        Value::Null => None,
        Value::Object(m) => {
            let children = fields(m);
            (!children.is_empty()).then(|| Node::group(label, children))
        }
        Value::Array(items) => {
            if items.is_empty() {
                return None;
            }
            if items.iter().all(|x| !x.is_object() && !x.is_array()) {
                let joined: Vec<String> = items.iter().filter_map(scalar).collect();
                return Some(Node::leaf(label, clip(&joined.join(", "))));
            }
            Some(Node::group(label, list(label, items)))
        }
        other => {
            let s = scalar(other)?;
            (!s.is_empty()).then(|| Node::leaf(label, s))
        }
    }
}

/// A JSON document as tree nodes. A list with one item that has no real
/// name (`system_profiler`'s overviews) is shown by its fields, without a
/// group around them.
pub fn from_json(v: &Value) -> Vec<Node> {
    // `system_profiler` names a lone overview with a code such as
    // `hardware_overview`; a real name ("Apple M5 Max") is kept as a group.
    let placeholder = |m: &serde_json::Map<String, Value>| {
        m.get("_name").and_then(Value::as_str).map_or(true, |n| {
            !n.contains(' ') && n.contains('_') && n == n.to_lowercase()
        })
    };
    match v {
        Value::Array(items) if items.len() == 1 => match &items[0] {
            Value::Object(m) if placeholder(m) => fields(m),
            _ => list("Item", items),
        },
        Value::Array(items) => list("Item", items),
        Value::Object(m) => fields(m),
        other => node("Value", other).into_iter().collect(),
    }
}

/// Lines of `key: value` (or `key=value`) text as leaves, in order.
pub fn from_pairs(text: &str, sep: char) -> Vec<Node> {
    text.lines()
        .filter_map(|l| {
            let (k, v) = l.split_once(sep)?;
            let (k, v) = (k.trim(), v.trim());
            (!k.is_empty() && !v.is_empty()).then(|| Node::leaf(pretty_key(k), clip(v)))
        })
        .collect()
}

/// A row of the tree as the page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub depth: usize,
    pub has_children: bool,
    pub open: bool,
}

/// Rows above this many keep a new tree closed, so a section with hundreds
/// of apps or fonts opens as a short list of names.
const OPEN_ALL_LIMIT: usize = 250;

/// A section's nodes and which groups are open.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    open: HashSet<Vec<usize>>,
    /// The path of each row last listed, for [`Tree::toggle`].
    paths: Vec<Vec<usize>>,
}

impl Tree {
    /// A tree with every group open, unless it is large; then all closed.
    pub fn new(nodes: Vec<Node>) -> Self {
        let mut t = Self {
            nodes,
            ..Default::default()
        };
        if count(&t.nodes) <= OPEN_ALL_LIMIT {
            let mut all = HashSet::new();
            fn walk(nodes: &[Node], path: &mut Vec<usize>, all: &mut HashSet<Vec<usize>>) {
                for (i, n) in nodes.iter().enumerate() {
                    path.push(i);
                    if !n.children.is_empty() {
                        all.insert(path.clone());
                        walk(&n.children, path, all);
                    }
                    path.pop();
                }
            }
            walk(&t.nodes, &mut Vec::new(), &mut all);
            t.open = all;
        }
        t
    }

    /// The rows to show: every node whose groups above it are open.
    pub fn rows(&mut self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut paths = Vec::new();
        fn walk(
            nodes: &[Node],
            open: &HashSet<Vec<usize>>,
            path: &mut Vec<usize>,
            rows: &mut Vec<Row>,
            paths: &mut Vec<Vec<usize>>,
        ) {
            for (i, n) in nodes.iter().enumerate() {
                path.push(i);
                let is_open = open.contains(path);
                rows.push(Row {
                    label: n.label.clone(),
                    value: n.value.clone(),
                    depth: path.len() - 1,
                    has_children: !n.children.is_empty(),
                    open: is_open,
                });
                paths.push(path.clone());
                if is_open {
                    walk(&n.children, open, path, rows, paths);
                }
                path.pop();
            }
        }
        walk(
            &self.nodes,
            &self.open,
            &mut Vec::new(),
            &mut rows,
            &mut paths,
        );
        self.paths = paths;
        rows
    }

    /// Open or close the group on row `row` of the last [`Tree::rows`].
    pub fn toggle(&mut self, row: usize) {
        let Some(path) = self.paths.get(row) else {
            return;
        };
        if !self.open.remove(path) {
            self.open.insert(path.clone());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

fn count(nodes: &[Node]) -> usize {
    nodes.iter().map(|n| 1 + count(&n.children)).sum()
}

/// Run a program and return its standard output, or a short error.
#[allow(dead_code)]
pub(crate) fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|e| format!("{program}: {e}"))?;
    if !out.status.success() && out.stdout.is_empty() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{program} failed: {}", err.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[allow(dead_code)]
fn json_of(text: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|e| format!("unreadable output: {e}"))
}

// ---------------------------------------------------------------------------
// macOS: system_profiler
// ---------------------------------------------------------------------------

#[cfg(target_os = "macos")]
mod os {
    use super::*;

    pub const SECTIONS: &[Section] = &[
        s("Hardware", "Hardware Overview", "SPHardwareDataType"),
        s("Hardware", "Memory", "SPMemoryDataType"),
        s("Hardware", "Audio", "SPAudioDataType"),
        s("Hardware", "Bluetooth", "SPBluetoothDataType"),
        s("Hardware", "Camera", "SPCameraDataType"),
        s("Hardware", "Card Reader", "SPCardReaderDataType"),
        s("Hardware", "Graphics/Displays", "SPDisplaysDataType"),
        s("Hardware", "Controller", "SPiBridgeDataType"),
        s("Hardware", "NVMExpress", "SPNVMeDataType"),
        s("Hardware", "PCI", "SPPCIDataType"),
        s("Hardware", "SPI", "SPSPIDataType"),
        s("Hardware", "Secure Element", "SPSecureElementDataType"),
        s("Hardware", "Smart Cards", "SPSmartCardsDataType"),
        s("Hardware", "Storage", "SPStorageDataType"),
        s("Hardware", "Thunderbolt/USB4", "SPThunderboltDataType"),
        s("Hardware", "USB", "SPUSBHostDataType"),
        s("Hardware", "Power", "SPPowerDataType"),
        s("Network", "Network Overview", NETWORK_OVERVIEW),
        s("Network", "Wi-Fi", "SPAirPortDataType"),
        s("Network", "Ethernet Cards", "SPEthernetDataType"),
        s("Network", "Network", "SPNetworkDataType"),
        s("Network", "Locations", "SPNetworkLocationDataType"),
        s("Network", "Network Volumes", "SPNetworkVolumeDataType"),
        s("Network", "Firewall", "SPFirewallDataType"),
        s("Software", "Software Overview", "SPSoftwareDataType"),
        s("Software", "Applications", "SPApplicationsDataType"),
        s("Software", "Extensions", "SPExtensionsDataType"),
        s("Software", "Frameworks", "SPFrameworksDataType"),
        s("Software", "Fonts", "SPFontsDataType"),
        s("Software", "Installations", "SPInstallHistoryDataType"),
        s("Software", "Legacy Software", "SPLegacySoftwareDataType"),
        s("Software", "Developer Tools", "SPDeveloperToolsDataType"),
        s("Software", "Language and Region", "SPInternationalDataType"),
        s("Software", "Logs", "SPLogsDataType"),
        s("Software", "Printers", "SPPrintersDataType"),
        s("Software", "Printer Software", "SPPrintersSoftwareDataType"),
        s("Software", "Startup Items", "SPStartupItemDataType"),
        s("Software", "Accessibility", "SPUniversalAccessDataType"),
    ];

    pub fn load(id: &str) -> Result<Vec<Node>, String> {
        if !SECTIONS.iter().any(|s| s.id == id) {
            return Err(format!("unknown section {id}"));
        }
        let out = run(
            "/usr/sbin/system_profiler",
            &["-json", "-detailLevel", "full", id],
        )?;
        let doc = json_of(&out)?;
        Ok(doc.get(id).map(from_json).unwrap_or_default())
    }

    pub fn interfaces() -> Result<Vec<Iface>, String> {
        let text = |program: &str, args: &[&str]| run(program, args).unwrap_or_default();
        let routers = mac_net::routers(&text("/usr/sbin/netstat", &["-rn", "-f", "inet"]));
        let dns = mac_net::dns(&text("/usr/sbin/scutil", &["--dns"]));
        let services = mac_net::services(&text(
            "/usr/sbin/networksetup",
            &["-listnetworkserviceorder"],
        ));
        let mut out = Vec::new();
        for (mut i, active) in mac_net::ifconfig(&run("/sbin/ifconfig", &[])?) {
            if !active || !i.has_address() {
                continue;
            }
            i.routers = routers
                .iter()
                .filter(|(n, _)| *n == i.name)
                .map(|(_, g)| g.clone())
                .collect();
            i.dns = dns
                .iter()
                .find(|(n, _)| *n == i.name)
                .map(|(_, s)| s.clone())
                .unwrap_or_default();
            // macOS hides MAC addresses from some processes (`ifconfig`
            // then prints 02:00:00:00:00:00); networksetup still has the
            // hardware address.
            if i.mac.as_deref().map_or(true, mac_net::is_redacted) {
                i.mac = mac_net::mac_address(&text(
                    "/usr/sbin/networksetup",
                    &["-getmacaddress", &i.name],
                ));
            }
            if let Some((_, service)) = services.iter().find(|(d, _)| *d == i.name) {
                i.title = Some(service.clone());
                // The service name came from networksetup itself.
                i.dhcp_client_id =
                    mac_net::client_id(&text("/usr/sbin/networksetup", &["-getinfo", service]));
            }
            out.push(i);
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// Linux: /sys, /proc and standard tools
// ---------------------------------------------------------------------------

#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod linux {
    use super::*;

    /// `lscpu -J`: `{"lscpu": [{"field": "Architecture:", "data": "x86_64"}, ...]}`.
    pub fn lscpu(v: &Value) -> Vec<Node> {
        fn walk(items: &[Value]) -> Vec<Node> {
            items
                .iter()
                .filter_map(|i| {
                    let field = i.get("field")?.as_str()?.trim_end_matches(':').trim();
                    let data = i.get("data").and_then(Value::as_str).unwrap_or("");
                    match i.get("children").and_then(Value::as_array) {
                        Some(c) if !c.is_empty() => {
                            let mut g = Node::group(field, walk(c));
                            g.value = clip(data);
                            Some(g)
                        }
                        _ => (!data.is_empty()).then(|| Node::leaf(field, clip(data))),
                    }
                })
                .collect()
        }
        v.get("lscpu")
            .and_then(Value::as_array)
            .map(|a| walk(a))
            .unwrap_or_default()
    }

    /// `lsblk -J`: block devices, partitions nested under their disk.
    pub fn lsblk(v: &Value) -> Vec<Node> {
        fn walk(items: &[Value]) -> Vec<Node> {
            items
                .iter()
                .filter_map(|d| {
                    let m = d.as_object()?;
                    let name = m.get("name")?.as_str()?.to_string();
                    let mut children: Vec<Node> = m
                        .iter()
                        .filter(|(k, _)| !matches!(k.as_str(), "name" | "children"))
                        .filter_map(|(k, v)| node(&pretty_key(k), v))
                        .collect();
                    if let Some(c) = m.get("children").and_then(Value::as_array) {
                        children.extend(walk(c));
                    }
                    Some(Node::group(name, children))
                })
                .collect()
        }
        v.get("blockdevices")
            .and_then(Value::as_array)
            .map(|a| walk(a))
            .unwrap_or_default()
    }

    /// `ip -j addr`: interfaces with their addresses.
    pub fn ip_addr(v: &Value) -> Vec<Node> {
        let Some(list) = v.as_array() else {
            return Vec::new();
        };
        list.iter()
            .filter_map(|i| {
                let m = i.as_object()?;
                let name = m.get("ifname")?.as_str()?.to_string();
                let mut children = Vec::new();
                for (k, label) in [
                    ("operstate", "State"),
                    ("address", "MAC Address"),
                    ("mtu", "MTU"),
                    ("link_type", "Link Type"),
                ] {
                    if let Some(n) = m.get(k).and_then(|v| node(label, v)) {
                        children.push(n);
                    }
                }
                if let Some(flags) = m.get("flags").and_then(|v| node("Flags", v)) {
                    children.push(flags);
                }
                for a in m
                    .get("addr_info")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let fam = match a.get("family").and_then(Value::as_str) {
                        Some("inet") => "IPv4",
                        Some("inet6") => "IPv6",
                        _ => "Address",
                    };
                    let local = a.get("local").and_then(Value::as_str).unwrap_or("");
                    let prefix = a.get("prefixlen").and_then(Value::as_u64);
                    let value = match prefix {
                        Some(p) => format!("{local}/{p}"),
                        None => local.to_string(),
                    };
                    children.push(Node::leaf(fam, value));
                }
                Some(Node::group(name, children))
            })
            .collect()
    }

    /// `ip -j addr`, `ip -j route show default` and the DNS servers of
    /// each interface (`""` for all): the interfaces that are up and have
    /// an address.
    pub fn ifaces(addr: &Value, routes: &Value, dns: &[(String, Vec<String>)]) -> Vec<Iface> {
        let Some(list) = addr.as_array() else {
            return Vec::new();
        };
        list.iter()
            .filter_map(|i| {
                let m = i.as_object()?;
                let name = m.get("ifname")?.as_str()?.to_string();
                let flags: Vec<&str> = m
                    .get("flags")
                    .and_then(Value::as_array)
                    .map(|f| f.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                let state = m.get("operstate").and_then(Value::as_str).unwrap_or("");
                // Tunnels report UNKNOWN even while working.
                let up = state == "UP" || (state == "UNKNOWN" && flags.contains(&"LOWER_UP"));
                if flags.contains(&"LOOPBACK") || !up {
                    return None;
                }
                let mut f = Iface {
                    name: name.clone(),
                    mac: m
                        .get("address")
                        .and_then(Value::as_str)
                        .filter(|a| *a != "00:00:00:00:00:00")
                        .map(str::to_string),
                    mtu: m.get("mtu").and_then(Value::as_u64),
                    ..Default::default()
                };
                let addrs = m.get("addr_info").and_then(Value::as_array);
                for a in addrs.into_iter().flatten() {
                    let local = a.get("local").and_then(Value::as_str).unwrap_or("");
                    let prefix = a.get("prefixlen").and_then(Value::as_u64).unwrap_or(0);
                    match a.get("family").and_then(Value::as_str) {
                        Some("inet") => {
                            f.ipv4.push(local.to_string());
                            f.masks.push(mask_of_prefix(prefix as u32));
                        }
                        Some("inet6") => f.ipv6.push(format!("{local}/{prefix}")),
                        _ => {}
                    }
                }
                f.routers = routes
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|r| r.get("dev").and_then(Value::as_str) == Some(name.as_str()))
                    .filter_map(|r| r.get("gateway")?.as_str().map(str::to_string))
                    .collect();
                f.dns = dns
                    .iter()
                    .find(|(n, _)| *n == name || n.is_empty())
                    .map(|(_, s)| s.clone())
                    .unwrap_or_default();
                Some(f).filter(Iface::has_address)
            })
            .collect()
    }

    /// `resolvectl dns`: `Link 2 (eth0): 8.8.8.8 1.1.1.1`, per interface.
    pub fn resolvectl(text: &str) -> Vec<(String, Vec<String>)> {
        text.lines()
            .filter_map(|l| {
                let (_, rest) = l.split_once('(')?;
                let (name, servers) = rest.split_once("):")?;
                let s: Vec<String> = servers.split_whitespace().map(str::to_string).collect();
                (!s.is_empty()).then(|| (name.to_string(), s))
            })
            .collect()
    }

    /// `/etc/resolv.conf`: the system-wide servers.
    pub fn resolv_conf(text: &str) -> Vec<String> {
        text.lines()
            .filter_map(|l| l.trim().strip_prefix("nameserver"))
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }

    /// `nmcli -g DHCP4.OPTION device show <if>`: the client ID it sent.
    pub fn nm_client_id(text: &str) -> Option<String> {
        text.split(['|', '\n']).find_map(|o| {
            let (k, v) = o.split_once('=')?;
            let key = k.trim();
            let known = matches!(
                key,
                "dhcp_client_identifier" | "client_id" | "dhcp_client_id"
            );
            known
                .then(|| v.trim().to_string())
                .filter(|v| !v.is_empty())
        })
    }

    /// `lspci -vmm` and similar: blank-line separated blocks of `Key:\tValue`.
    pub fn blocks(text: &str, name_keys: &[&str]) -> Vec<Node> {
        text.split("\n\n")
            .filter_map(|b| {
                let leaves = from_pairs(b, ':');
                let name = name_keys
                    .iter()
                    .find_map(|k| leaves.iter().find(|n| n.label == pretty_key(k)))
                    .map(|n| n.value.clone())?;
                Some(Node::group(name, leaves))
            })
            .collect()
    }
}

#[cfg(target_os = "linux")]
mod os {
    use super::linux::*;
    use super::*;
    use std::fs;
    use std::path::Path;

    pub const SECTIONS: &[Section] = &[
        s("Hardware", "Hardware Overview", "overview"),
        s("Hardware", "Processor", "cpu"),
        s("Hardware", "Memory", "memory"),
        s("Hardware", "Graphics/Displays", "graphics"),
        s("Hardware", "Storage", "storage"),
        s("Hardware", "PCI", "pci"),
        s("Hardware", "USB", "usb"),
        s("Hardware", "Power", "power"),
        s("Hardware", "Sensors", "sensors"),
        s("Network", "Network Overview", NETWORK_OVERVIEW),
        s("Network", "Network", "network"),
        s("Software", "Software Overview", "software"),
        s("Software", "Kernel Modules", "modules"),
    ];

    fn read(path: impl AsRef<Path>) -> Option<String> {
        let s = fs::read_to_string(path).ok()?;
        let s = s.trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    fn leaves_from(dir: &Path, files: &[(&str, &str)]) -> Vec<Node> {
        files
            .iter()
            .filter_map(|(f, label)| read(dir.join(f)).map(|v| Node::leaf(*label, v)))
            .collect()
    }

    fn dirs(path: &str) -> Vec<std::path::PathBuf> {
        let mut v: Vec<_> = fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        v.sort();
        v
    }

    fn link_name(p: &Path) -> Option<String> {
        fs::read_link(p)
            .ok()?
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    }

    pub fn load(id: &str) -> Result<Vec<Node>, String> {
        let dmi = Path::new("/sys/class/dmi/id");
        Ok(match id {
            "overview" => {
                let mut n = leaves_from(
                    dmi,
                    &[
                        ("sys_vendor", "Manufacturer"),
                        ("product_name", "Model Name"),
                        ("product_version", "Model Version"),
                        ("product_family", "Family"),
                        ("board_vendor", "Board Manufacturer"),
                        ("board_name", "Board"),
                        ("bios_vendor", "Firmware Vendor"),
                        ("bios_version", "Firmware Version"),
                        ("bios_date", "Firmware Date"),
                        ("chassis_type", "Chassis Type"),
                    ],
                );
                let mut sys = sysinfo::System::new();
                sys.refresh_cpu_all();
                sys.refresh_memory();
                if let Some(c) = sys.cpus().first() {
                    n.push(Node::leaf("Processor", c.brand().trim()));
                }
                n.push(Node::leaf(
                    "Logical Processors",
                    sys.cpus().len().to_string(),
                ));
                if let Some(p) = sysinfo::System::physical_core_count() {
                    n.push(Node::leaf("Cores", p.to_string()));
                }
                n.push(Node::leaf(
                    "Memory",
                    crate::format::bytes(sys.total_memory()),
                ));
                if let Some(h) = sysinfo::System::host_name() {
                    n.push(Node::leaf("Host Name", h));
                }
                n
            }
            "cpu" => match run("lscpu", &["-J"]).and_then(|o| json_of(&o)) {
                Ok(v) => lscpu(&v),
                // Older lscpu: the first processor of /proc/cpuinfo.
                Err(_) => {
                    let info = read("/proc/cpuinfo").unwrap_or_default();
                    from_pairs(info.split("\n\n").next().unwrap_or(""), ':')
                }
            },
            "memory" => from_pairs(&read("/proc/meminfo").unwrap_or_default(), ':'),
            "graphics" => dirs("/sys/class/drm")
                .into_iter()
                .filter(|p| {
                    p.file_name().is_some_and(|n| {
                        let n = n.to_string_lossy();
                        n.starts_with("card") && !n.contains('-')
                    })
                })
                .map(|card| {
                    let dev = card.join("device");
                    let mut c = leaves_from(
                        &dev,
                        &[
                            ("vendor", "Vendor ID"),
                            ("device", "Device ID"),
                            ("subsystem_vendor", "Subsystem Vendor"),
                            ("mem_info_vram_total", "VRAM (bytes)"),
                        ],
                    );
                    if let Some(d) = link_name(&dev.join("driver")) {
                        c.insert(0, Node::leaf("Driver", d));
                    }
                    let name = card
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    for conn in dirs("/sys/class/drm") {
                        let cn = conn
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        let Some(port) = cn.strip_prefix(&format!("{name}-")) else {
                            continue;
                        };
                        let mut d =
                            leaves_from(&conn, &[("status", "Status"), ("enabled", "Enabled")]);
                        if let Some(modes) = read(conn.join("modes")) {
                            d.push(Node::leaf("Modes", clip(&modes.replace('\n', ", "))));
                        }
                        c.push(Node::group(port, d));
                    }
                    Node::group(name, c)
                })
                .collect(),
            "storage" => {
                let out = run(
                    "lsblk",
                    &[
                        "-J",
                        "-o",
                        "NAME,SIZE,TYPE,MODEL,SERIAL,TRAN,FSTYPE,MOUNTPOINT",
                    ],
                )?;
                lsblk(&json_of(&out)?)
            }
            "pci" => blocks(&run("lspci", &["-vmm"])?, &["Device"]),
            "usb" => dirs("/sys/bus/usb/devices")
                .into_iter()
                .filter(|p| p.join("idVendor").exists())
                .map(|p| {
                    let c = leaves_from(
                        &p,
                        &[
                            ("manufacturer", "Manufacturer"),
                            ("product", "Product"),
                            ("idVendor", "Vendor ID"),
                            ("idProduct", "Product ID"),
                            ("serial", "Serial Number"),
                            ("speed", "Speed (Mb/s)"),
                            ("version", "USB Version"),
                            ("bMaxPower", "Max Power"),
                        ],
                    );
                    let name = read(p.join("product")).unwrap_or_else(|| {
                        p.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned()
                    });
                    Node::group(name, c)
                })
                .collect(),
            "power" => dirs("/sys/class/power_supply")
                .into_iter()
                .map(|p| {
                    let uevent = read(p.join("uevent")).unwrap_or_default();
                    let leaves = from_pairs(&uevent.replace("POWER_SUPPLY_", ""), '=');
                    let name = p
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    Node::group(name, leaves)
                })
                .collect(),
            "sensors" => {
                let comps = sysinfo::Components::new_with_refreshed_list();
                comps
                    .list()
                    .iter()
                    .filter_map(|c| {
                        Some(Node::leaf(
                            c.label(),
                            crate::format::celsius(c.temperature()?),
                        ))
                    })
                    .collect()
            }
            "network" => ip_addr(&json_of(&run("ip", &["-j", "addr"])?)?),
            "software" => {
                let mut n = from_pairs(&read("/etc/os-release").unwrap_or_default(), '=')
                    .into_iter()
                    .map(|mut l| {
                        l.value = l.value.trim_matches('"').to_string();
                        l
                    })
                    .collect::<Vec<_>>();
                if let Some(k) = sysinfo::System::kernel_version() {
                    n.push(Node::leaf("Kernel Version", k));
                }
                n.push(Node::leaf(
                    "Time Since Boot",
                    crate::format::uptime(sysinfo::System::uptime()),
                ));
                if let Ok(u) = std::env::var("USER") {
                    n.push(Node::leaf("User Name", u));
                }
                n
            }
            "modules" => read("/proc/modules")
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let mut f = l.split_whitespace();
                    let name = f.next()?;
                    let size = f.next()?.parse::<u64>().ok()?;
                    Some(Node::leaf(name, crate::format::bytes(size)))
                })
                .collect(),
            other => return Err(format!("unknown section {other}")),
        })
    }

    pub fn interfaces() -> Result<Vec<Iface>, String> {
        let addr = json_of(&run("ip", &["-j", "addr"])?)?;
        let routes = run("ip", &["-j", "route", "show", "default"])
            .and_then(|o| json_of(&o))
            .unwrap_or(Value::Null);
        // systemd-resolved knows the servers of each interface; otherwise
        // resolv.conf's apply to all ("" matches every interface).
        let mut dns = run("resolvectl", &["dns"])
            .map(|o| resolvectl(&o))
            .unwrap_or_default();
        if dns.is_empty() {
            let global = resolv_conf(&read("/etc/resolv.conf").unwrap_or_default());
            dns.push((String::new(), global));
        }
        let mut ifs = ifaces(&addr, &routes, &dns);
        for i in &mut ifs {
            let dev = Path::new("/sys/class/net").join(&i.name);
            i.speed = read(dev.join("speed"))
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|s| *s > 0.0)
                .map(rate);
            i.duplex = read(dev.join("duplex"))
                .filter(|d| d != "unknown")
                .map(|d| words(&d));
            // NetworkManager knows the DHCP options it used, when it runs the interface.
            i.dhcp_client_id = run("nmcli", &["-g", "DHCP4.OPTION", "device", "show", &i.name])
                .ok()
                .and_then(|t| nm_client_id(&t));
        }
        Ok(ifs)
    }
}

// ---------------------------------------------------------------------------
// Windows: CIM classes through PowerShell
// ---------------------------------------------------------------------------

#[cfg(target_os = "windows")]
mod os {
    use super::*;

    pub const SECTIONS: &[Section] = &[
        s("Hardware", "Hardware Overview", "Win32_ComputerSystem"),
        s("Hardware", "Firmware", "Win32_BIOS"),
        s("Hardware", "Motherboard", "Win32_BaseBoard"),
        s("Hardware", "Processor", "Win32_Processor"),
        s("Hardware", "Memory", "Win32_PhysicalMemory"),
        s("Hardware", "Graphics/Displays", "Win32_VideoController"),
        s("Hardware", "Monitors", "Win32_DesktopMonitor"),
        s("Hardware", "Audio", "Win32_SoundDevice"),
        s("Hardware", "Disk Drives", "Win32_DiskDrive"),
        s("Hardware", "Volumes", "Win32_LogicalDisk"),
        s("Hardware", "USB Controllers", "Win32_USBController"),
        s("Hardware", "Plug and Play Devices", "Win32_PnPEntity"),
        s("Hardware", "Power", "Win32_Battery"),
        s("Network", "Network Overview", NETWORK_OVERVIEW),
        s(
            "Network",
            "Network Adapters",
            "Win32_NetworkAdapterConfiguration",
        ),
        s("Software", "Software Overview", "Win32_OperatingSystem"),
        s("Software", "Updates", "Win32_QuickFixEngineering"),
        s("Software", "Services", "Win32_Service"),
        s("Software", "Startup Items", "Win32_StartupCommand"),
        s("Software", "Printers", "Win32_Printer"),
    ];

    pub fn load(id: &str) -> Result<Vec<Node>, String> {
        // Only names from the fixed list above reach the command line.
        if !SECTIONS.iter().any(|s| s.id == id) {
            return Err(format!("unknown section {id}"));
        }
        let filter = if id == "Win32_NetworkAdapterConfiguration" {
            " -Filter 'IPEnabled = True'"
        } else {
            ""
        };
        let script = format!(
            "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
             Get-CimInstance -ClassName {id}{filter} | \
             Select-Object -Property * -ExcludeProperty Cim*,PSComputerName | \
             ConvertTo-Json -Depth 3 -Compress"
        );
        let out = run(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        )?;
        if out.trim().is_empty() {
            return Ok(Vec::new());
        }
        let v = json_of(&out)?;
        // One instance comes back as an object, several as a list.
        Ok(match v {
            Value::Object(ref m) => fields(m),
            ref other => from_json(other),
        })
    }

    /// The adapters that are up, with what `Get-NetIPConfiguration`,
    /// `Get-NetIPAddress` and `Get-NetIPInterface` know of each, and the
    /// DHCP client ID from the registry when one is set.
    const INTERFACES: &str = r#"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Get-NetAdapter | Where-Object Status -eq 'Up' | ForEach-Object {
  $ix = $_.ifIndex
  $c  = Get-NetIPConfiguration -InterfaceIndex $ix -ErrorAction SilentlyContinue
  $i4 = Get-NetIPInterface -InterfaceIndex $ix -AddressFamily IPv4 -ErrorAction SilentlyContinue
  $a4 = @(Get-NetIPAddress -InterfaceIndex $ix -AddressFamily IPv4 -ErrorAction SilentlyContinue)
  $a6 = @(Get-NetIPAddress -InterfaceIndex $ix -AddressFamily IPv6 -ErrorAction SilentlyContinue)
  $key = "HKLM:\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\$($_.InterfaceGuid)"
  $reg = Get-ItemProperty -Path $key -ErrorAction SilentlyContinue
  [pscustomobject]@{
    Name = $_.Name; Description = $_.InterfaceDescription; Mac = $_.MacAddress
    Speed = $_.LinkSpeed; Duplex = $_.FullDuplex; Mtu = $i4.NlMtu
    IPv4 = @($a4 | ForEach-Object IPAddress); Prefix4 = @($a4 | ForEach-Object PrefixLength)
    IPv6 = @($a6 | ForEach-Object IPAddress); Prefix6 = @($a6 | ForEach-Object PrefixLength)
    Router = @($c.IPv4DefaultGateway | ForEach-Object NextHop)
    Dns = @($c.DNSServer | ForEach-Object ServerAddresses)
    ClientId = $reg.DhcpClientIdentifier
  }
} | ConvertTo-Json -Depth 3 -Compress
"#;

    pub fn interfaces() -> Result<Vec<Iface>, String> {
        let out = run(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", INTERFACES],
        )?;
        if out.trim().is_empty() {
            return Ok(Vec::new());
        }
        Ok(windows_ifaces(&json_of(&out)?)
            .into_iter()
            .filter(Iface::has_address)
            .collect())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
mod os {
    use super::*;
    pub const SECTIONS: &[Section] = &[];
    pub fn load(id: &str) -> Result<Vec<Node>, String> {
        Err(format!("unknown section {id}"))
    }
    pub fn interfaces() -> Result<Vec<Iface>, String> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn keys_become_readable_labels() {
        assert_eq!(pretty_key("coreaudio_device_srate"), "Device Srate");
        assert_eq!(pretty_key("controller_firmwareVersion"), "Firmware Version");
        assert_eq!(pretty_key("device_productID"), "Product ID");
        assert_eq!(
            pretty_key("sppower_battery_cycle_count"),
            "Battery Cycle Count"
        );
        assert_eq!(
            pretty_key("_spdisplays_display-product-id"),
            "Display Product Id"
        );
        assert_eq!(pretty_key("platform_UUID"), "Hardware UUID", "renamed");
        assert_eq!(pretty_key("domain_UUID"), "Domain UUID");
        assert_eq!(pretty_key("TotalPhysicalMemory"), "Total Physical Memory");
        assert_eq!(pretty_key("SMBIOSBIOSVersion"), "SMBIOSBIOS Version");
        assert_eq!(pretty_key("device_connected"), "Connected");
        assert_eq!(pretty_key("spi"), "Spi", "too short to be a namespace");
        assert_eq!(pretty_key("IPv4"), "IPv4");
        assert_eq!(
            pretty_key("ARPResolvedIPAddress"),
            "ARP Resolved IP Address"
        );
        assert_eq!(pretty_key("chip_type"), "Chip", "renamed");
    }

    #[test]
    fn coded_values_become_words_and_the_rest_is_kept() {
        assert_eq!(pretty_value("spaudio_yes"), "Yes");
        assert_eq!(
            pretty_value("activation_lock_enabled"),
            "Activation Lock Enabled"
        );
        assert_eq!(pretty_value("coreaudio_device_type_builtin"), "Builtin");
        assert_eq!(pretty_value("attrib_off"), "Off");
        assert_eq!(
            pretty_value("spdisplays_built-in-liquid-retina-xdr"),
            "Built In Liquid Retina Xdr"
        );
        assert_eq!(pretty_value("Apple Inc."), "Apple Inc.");
        assert_eq!(pretty_value("yes"), "Yes");
        assert_eq!(pretty_value("FALSE"), "No");
        assert_eq!(
            pretty_value("/System/Applications/Text_Edit.app"),
            "/System/Applications/Text_Edit.app"
        );
        assert_eq!(pretty_value("Z1N2000UGLL/A"), "Z1N2000UGLL/A");
        let long = "x".repeat(MAX_VALUE + 50);
        assert_eq!(
            pretty_value(&long).chars().count(),
            MAX_VALUE + 1,
            "clipped with …"
        );
    }

    #[test]
    fn system_profiler_json_becomes_a_tree() {
        // Shapes from SPHardwareDataType, SPAudioDataType and SPBluetoothDataType.
        let hw = json!([{"_name": "hardware_overview", "chip_type": "Apple M5 Max",
                          "physical_memory": "128 GB"}]);
        assert_eq!(
            from_json(&hw),
            [
                Node::leaf("Chip", "Apple M5 Max"),
                Node::leaf("Memory", "128 GB")
            ],
            "a single overview is shown flat"
        );
        let audio = json!([{"_name": "coreaudio_device", "_items": [
            {"_name": "MacBook Pro Speakers", "coreaudio_device_output": 2,
             "coreaudio_default_audio_output_device": "spaudio_yes"}]}]);
        assert_eq!(
            from_json(&audio),
            [Node::group(
                "MacBook Pro Speakers",
                vec![
                    Node::leaf("Default Audio Output Device", "Yes"),
                    Node::leaf("Device Output", "2")
                ]
            )]
        );
        let gpu = json!([{"_name": "Apple M5 Max", "sppci_cores": "40"}]);
        assert_eq!(
            from_json(&gpu),
            [Node::group(
                "Apple M5 Max",
                vec![Node::leaf("Total Number of Cores", "40")]
            )],
            "a real name stays as a group"
        );
        let bt = json!([{"controller_properties": {"controller_state": "attrib_on"},
            "device_connected": [{"Rich's Gray Mouse": {"device_address": "10:94"}}]}]);
        assert_eq!(
            from_json(&bt),
            [
                Node::group("Properties", vec![Node::leaf("State", "On")]),
                Node::group(
                    "Connected",
                    vec![Node::group(
                        "Rich's Gray Mouse",
                        vec![Node::leaf("Address", "10:94")]
                    )]
                ),
            ]
        );
    }

    #[test]
    fn lists_join_or_number_and_nulls_are_dropped() {
        // (Keys come out sorted, as serde_json keeps them.)
        let v = json!({"signed_by": ["A", "B"], "Routes": [{"x": 1}, {"x": 2}], "Gone": null,
                       "Empty": [], "Flag": true});
        assert_eq!(
            from_json(&v),
            [
                Node::leaf("Flag", "Yes"),
                Node::group(
                    "Routes",
                    vec![
                        Node::group("Routes 1", vec![Node::leaf("X", "1")]),
                        Node::group("Routes 2", vec![Node::leaf("X", "2")]),
                    ]
                ),
                Node::leaf("Signed By", "A, B"),
            ]
        );
    }

    #[test]
    fn cim_instances_are_named_by_name_or_caption() {
        let v = json!([{"Name": "Intel(R) UHD Graphics", "AdapterRAM": 1073741824, "Status": "OK"},
                       {"Caption": "Realtek Audio", "Status": "OK"}]);
        let n = from_json(&v);
        assert_eq!(n[0].label, "Intel(R) UHD Graphics");
        assert_eq!(n[0].children[0], Node::leaf("Adapter RAM", "1073741824"));
        assert_eq!(n[1].label, "Realtek Audio");
    }

    #[test]
    fn linux_tool_output_parses() {
        let cpu = json!({"lscpu": [{"field": "Architecture:", "data": "x86_64"},
            {"field": "Model name:", "data": "AMD Ryzen", "children": [{"field": "Thread(s) per core:", "data": "2"}]}]});
        let n = linux::lscpu(&cpu);
        assert_eq!(n[0], Node::leaf("Architecture", "x86_64"));
        assert_eq!(n[1].label, "Model name");
        assert_eq!(n[1].value, "AMD Ryzen");
        assert_eq!(n[1].children, [Node::leaf("Thread(s) per core", "2")]);

        let blk = json!({"blockdevices": [{"name": "nvme0n1", "size": "1.8T", "type": "disk", "mountpoint": null,
            "children": [{"name": "nvme0n1p1", "size": "512M", "type": "part", "mountpoint": "/boot"}]}]});
        let n = linux::lsblk(&blk);
        assert_eq!(n[0].label, "nvme0n1");
        assert_eq!(n[0].children[0], Node::leaf("Size", "1.8T"));
        assert_eq!(n[0].children.last().unwrap().label, "nvme0n1p1");

        let ip = json!([{"ifname": "eth0", "operstate": "UP", "address": "aa:bb",
            "addr_info": [{"family": "inet", "local": "10.0.1.5", "prefixlen": 24}]}]);
        let n = linux::ip_addr(&ip);
        assert_eq!(n[0].label, "eth0");
        assert!(n[0].children.contains(&Node::leaf("IPv4", "10.0.1.5/24")));

        let pci =
            "Slot:\t00:02.0\nClass:\tVGA compatible controller\nDevice:\tUHD Graphics 620\n\n\
                   Slot:\t00:1f.3\nDevice:\tAudio\n";
        let n = linux::blocks(pci, &["Device"]);
        assert_eq!(n.len(), 2);
        assert_eq!(n[0].label, "UHD Graphics 620");
        assert_eq!(
            n[0].children[1],
            Node::leaf("Class", "VGA compatible controller")
        );
    }

    #[test]
    fn groups_open_and_close_and_rows_follow() {
        let nodes = vec![
            Node::group(
                "A",
                vec![
                    Node::leaf("a1", "1"),
                    Node::group("B", vec![Node::leaf("b1", "2")]),
                ],
            ),
            Node::leaf("c", "3"),
        ];
        let mut t = Tree::new(nodes);
        let labels = |t: &mut Tree| t.rows().iter().map(|r| r.label.clone()).collect::<Vec<_>>();
        assert_eq!(
            labels(&mut t),
            ["A", "a1", "B", "b1", "c"],
            "small trees start open"
        );
        let rows = t.rows();
        assert_eq!(
            (rows[2].depth, rows[2].has_children, rows[2].open),
            (1, true, true)
        );
        t.toggle(2); // close B
        assert_eq!(labels(&mut t), ["A", "a1", "B", "c"]);
        t.toggle(0); // close A
        assert_eq!(labels(&mut t), ["A", "c"]);
        t.toggle(0); // open A: B stays closed
        assert_eq!(labels(&mut t), ["A", "a1", "B", "c"]);
        t.toggle(99); // no such row: nothing happens
        assert_eq!(labels(&mut t).len(), 4);
    }

    #[test]
    fn long_named_lists_are_sorted() {
        let apps: Vec<Value> = [
            "Zed", "about", "Mail", "b", "C", "d", "e", "f", "g", "h", "i",
        ]
        .iter()
        .map(|n| json!({"_name": n, "version": "1"}))
        .collect();
        let n = from_json(&Value::Array(apps));
        assert_eq!(n[0].label, "about");
        assert_eq!(n.last().unwrap().label, "Zed");
    }

    #[test]
    fn large_trees_start_closed() {
        let many: Vec<Node> = (0..300)
            .map(|i| Node::group(format!("App {i}"), vec![Node::leaf("Version", "1")]))
            .collect();
        let mut t = Tree::new(many);
        assert_eq!(t.rows().len(), 300, "names only");
    }

    #[test]
    fn each_group_starts_with_its_overview_then_goes_alphabetically() {
        let list = [
            s("Hardware", "USB", "a"),
            s("Hardware", "Hardware Overview", "b"),
            s("Hardware", "audio", "c"),
            s("Network", "Wi-Fi", "d"),
            s("Network", "Network Overview", "e"),
            s("Network", "Firewall", "f"),
            s("Software", "Fonts", "g"),
            s("Software", "Software Overview", "h"),
        ];
        let titles: Vec<&str> = sorted(&list).iter().map(|s| s.title).collect();
        assert_eq!(
            titles,
            [
                "Hardware Overview",
                "audio",
                "USB",
                "Network Overview",
                "Firewall",
                "Wi-Fi",
                "Software Overview",
                "Fonts"
            ]
        );
        let real = sections();
        assert!(
            real.iter().any(|s| s.id == NETWORK_OVERVIEW),
            "on this OS too"
        );
    }

    const IFCONFIG: &str = "lo0: flags=8049<UP,LOOPBACK,RUNNING,MULTICAST> mtu 16384
\tinet 127.0.0.1 netmask 0xff000000
en0: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST> mtu 1500
\tether 5a:eb:1c:6c:ed:6e
\tinet6 fe80::8e4:b5b6:88fa:a211%en0 prefixlen 64 secured scopeid 0x10
\tinet 10.0.1.66 netmask 0xffffff00 broadcast 10.0.1.255
\tinet6 fd0e:edc0:f113:4b42:f1:caed:cc60:b647 prefixlen 64 autoconf secured
\tmedia: autoselect
\tstatus: active
en3: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST> mtu 1500
\tether 42:a8:f7:61:91:af
\tmedia: none
\tstatus: inactive
en11: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST> mtu 9000
\tether f4:4d:ad:09:44:d5
\tinet 10.0.1.50 netmask 0xffffff00 broadcast 10.0.1.255
\tmedia: autoselect (10Gbase-T <full-duplex>)
\tstatus: active
";

    #[test]
    fn macos_ifconfig_and_friends_parse() {
        let ifs = mac_net::ifconfig(IFCONFIG);
        let names: Vec<(&str, bool)> = ifs.iter().map(|(i, a)| (i.name.as_str(), *a)).collect();
        assert_eq!(
            names,
            [("en0", true), ("en3", false), ("en11", true)],
            "no loopback"
        );
        let en0 = &ifs[0].0;
        assert_eq!(en0.ipv4, ["10.0.1.66"]);
        assert_eq!(en0.masks, ["255.255.255.0"]);
        assert_eq!(
            en0.ipv6,
            [
                "fe80::8e4:b5b6:88fa:a211/64",
                "fd0e:edc0:f113:4b42:f1:caed:cc60:b647/64"
            ]
        );
        assert_eq!(en0.speed, None, "Wi-Fi: no speed in its media line");
        let en11 = &ifs[2].0;
        assert_eq!(en11.speed.as_deref(), Some("10 Gb/s"));
        assert_eq!(en11.duplex.as_deref(), Some("Full"));
        assert_eq!(en11.mtu, Some(9000));
        assert!(!ifs[1].0.has_address());

        assert_eq!(mac_net::speed_of("1000baseT").as_deref(), Some("1 Gb/s"));
        assert_eq!(mac_net::speed_of("2500Base-T").as_deref(), Some("2.5 Gb/s"));
        assert_eq!(mac_net::speed_of("100baseTX").as_deref(), Some("100 Mb/s"));
        assert_eq!(mac_net::speed_of("autoselect"), None);

        let routes = "Destination        Gateway            Flags               Netif Expire
default            10.0.1.1           UGScg                en11
default            link#73            UCSIg           bridge100      !
10.0.1/24          link#8             UCS                  en11      !";
        assert_eq!(
            mac_net::routers(routes),
            [("en11".to_string(), "10.0.1.1".to_string())]
        );

        let dns = "DNS configuration

resolver #1
  nameserver[0] : 9.9.9.9

DNS configuration (for scoped queries)

resolver #1
  nameserver[0] : 8.8.8.8
  nameserver[1] : 1.1.1.1
  if_index : 8 (en11)

resolver #2
  nameserver[0] : 8.8.4.4
  if_index : 16 (en0)
";
        assert_eq!(
            mac_net::dns(dns),
            [
                (
                    "en11".to_string(),
                    vec!["8.8.8.8".to_string(), "1.1.1.1".to_string()]
                ),
                ("en0".to_string(), vec!["8.8.4.4".to_string()]),
            ]
        );

        let order = "(1) Wi-Fi\n(Hardware Port: Wi-Fi, Device: en0)\n\n\
                     (2) USB LAN\n(Hardware Port: USB 10/100/1G LAN, Device: en11)\n";
        assert_eq!(
            mac_net::services(order),
            [
                ("en0".to_string(), "Wi-Fi".to_string()),
                ("en11".to_string(), "USB 10/100/1G LAN".to_string())
            ]
        );
        assert_eq!(
            mac_net::mac_address("Ethernet Address: f4:4d:ad:09:44:d5 (Device: en11)\n").as_deref(),
            Some("f4:4d:ad:09:44:d5")
        );
        assert_eq!(
            mac_net::mac_address("bridge100 is not a hardware port\n"),
            None
        );
        assert_eq!(
            mac_net::mac_address("Ethernet Address: 02:00:00:00:00:00 (Device: en0)\n"),
            None
        );
        let info = "DHCP Configuration\nIP address: 10.0.1.66\nClient ID: MacBook-Pro-M5\n";
        assert_eq!(mac_net::client_id(info).as_deref(), Some("MacBook-Pro-M5"));
        assert_eq!(
            mac_net::client_id("DHCP Configuration\nClient ID: \n"),
            None
        );
        assert_eq!(
            mac_net::client_id("Manual Configuration\nClient ID: x\n"),
            None,
            "not DHCP"
        );
    }

    #[test]
    fn an_interface_becomes_a_group_with_its_details() {
        let i = Iface {
            name: "en0".into(),
            title: Some("Wi-Fi".into()),
            ipv4: vec!["10.0.1.66".into()],
            masks: vec!["255.255.255.0".into()],
            ipv6: vec!["fe80::1/64".into(), "fd0e::2/64".into()],
            routers: vec!["10.0.1.1".into()],
            dns: vec!["8.8.8.8".into(), "1.1.1.1".into()],
            dhcp_client_id: Some("MacBook".into()),
            mac: Some("5a:eb:1c:6c:ed:6e".into()),
            speed: None,
            duplex: None,
            mtu: Some(1500),
        };
        let n = iface_nodes(&[i]);
        assert_eq!(n[0].label, "Wi-Fi (en0)");
        assert_eq!(
            n[0].children,
            [
                Node::leaf("IPv4 Address", "10.0.1.66"),
                Node::leaf("Subnet Mask", "255.255.255.0"),
                Node::group(
                    "IPv6 Addresses",
                    vec![
                        Node::leaf("IPv6 Address 1", "fd0e::2/64"),
                        Node::leaf("IPv6 Address 2", "fe80::1/64 (link-local)"),
                    ]
                ),
                Node::leaf("Router", "10.0.1.1"),
                Node::leaf("DNS Servers", "8.8.8.8, 1.1.1.1"),
                Node::leaf("DHCP Client ID", "MacBook"),
                Node::leaf("MAC Address", "5a:eb:1c:6c:ed:6e"),
                Node::leaf("MTU", "1500"),
            ],
            "unknown speed and duplex are left out"
        );
        assert_eq!(mask_of_prefix(24), "255.255.255.0");
        assert_eq!(mask_of_prefix(0), "0.0.0.0");
        assert_eq!(mask_of_prefix(32), "255.255.255.255");
    }

    #[test]
    fn linux_interfaces_parse() {
        let addr = json!([
            {"ifname": "lo", "flags": ["LOOPBACK", "UP", "LOWER_UP"], "operstate": "UNKNOWN",
             "mtu": 65536, "addr_info": [{"family": "inet", "local": "127.0.0.1", "prefixlen": 8}]},
            {"ifname": "eth0", "flags": ["BROADCAST", "UP", "LOWER_UP"], "operstate": "UP",
             "mtu": 1500, "address": "aa:bb:cc:dd:ee:ff",
             "addr_info": [{"family": "inet", "local": "192.168.1.5", "prefixlen": 24},
                           {"family": "inet6", "local": "fe80::1", "prefixlen": 64}]},
            {"ifname": "wlan0", "flags": ["BROADCAST", "UP"], "operstate": "DOWN", "mtu": 1500,
             "addr_info": []},
            {"ifname": "wg0", "flags": ["POINTOPOINT", "UP", "LOWER_UP"], "operstate": "UNKNOWN",
             "mtu": 1420, "address": "00:00:00:00:00:00",
             "addr_info": [{"family": "inet", "local": "10.8.0.2", "prefixlen": 32}]}
        ]);
        let routes = json!([{"dst": "default", "gateway": "192.168.1.1", "dev": "eth0"}]);
        let dns = linux::resolvectl(
            "Global: 9.9.9.9\nLink 2 (eth0): 192.168.1.1 1.1.1.1\nLink 3 (wg0):\n",
        );
        let ifs = linux::ifaces(&addr, &routes, &dns);
        let names: Vec<&str> = ifs.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["eth0", "wg0"], "up, not loopback, with an address");
        assert_eq!(ifs[0].masks, ["255.255.255.0"]);
        assert_eq!(ifs[0].routers, ["192.168.1.1"]);
        assert_eq!(ifs[0].dns, ["192.168.1.1", "1.1.1.1"]);
        assert_eq!(ifs[1].mac, None, "a tunnel has no MAC");
        assert_eq!(ifs[1].masks, ["255.255.255.255"]);

        assert_eq!(
            linux::resolv_conf("# x\nnameserver 8.8.8.8\nsearch lan\nnameserver 1.1.1.1\n"),
            ["8.8.8.8", "1.1.1.1"]
        );
        let global = vec![(String::new(), vec!["8.8.8.8".to_string()])];
        assert_eq!(
            linux::ifaces(&addr, &routes, &global)[1].dns,
            ["8.8.8.8"],
            "resolv.conf applies to all"
        );
        assert_eq!(
            linux::nm_client_id(
                "dhcp_lease_time = 86400 | dhcp_client_identifier = 01:aa:bb:cc:dd:ee:ff | x = y"
            )
            .as_deref(),
            Some("01:aa:bb:cc:dd:ee:ff")
        );
        assert_eq!(linux::nm_client_id("dhcp_lease_time = 86400"), None);
    }

    #[test]
    fn windows_interfaces_parse() {
        // One adapter comes back as an object, with PowerShell's shapes.
        let one = json!({"Name": "Ethernet", "Description": "Intel(R) Ethernet I219-V",
            "Mac": "AA-BB-CC-DD-EE-FF", "Speed": "1 Gbps", "Duplex": true, "Mtu": 1500,
            "IPv4": ["192.168.1.20"], "Prefix4": [24], "IPv6": ["fe80::5", "2001:db8::5"],
            "Prefix6": [64, 64], "Router": ["192.168.1.1"], "Dns": ["192.168.1.1", "fe80::1"],
            "ClientId": [1, 170, 187]});
        let ifs = windows_ifaces(&one);
        assert_eq!(ifs.len(), 1);
        let i = &ifs[0];
        assert_eq!(i.name, "Ethernet");
        assert_eq!(i.title.as_deref(), Some("Intel(R) Ethernet I219-V"));
        assert_eq!(i.mac.as_deref(), Some("aa:bb:cc:dd:ee:ff"));
        assert_eq!(i.speed.as_deref(), Some("1 Gb/s"));
        assert_eq!(i.duplex.as_deref(), Some("Full"));
        assert_eq!(i.masks, ["255.255.255.0"]);
        assert_eq!(i.ipv6, ["fe80::5/64", "2001:db8::5/64"]);
        assert_eq!(i.dhcp_client_id.as_deref(), Some("01:aa:bb"));
        let many = json!([
            {"Name": "Wi-Fi", "IPv4": "10.0.0.4", "Prefix4": 22, "Router": [null], "ClientId": null},
            {"Name": "vEthernet"}
        ]);
        let ifs = windows_ifaces(&many);
        assert_eq!(ifs.len(), 2);
        assert_eq!(ifs[0].ipv4, ["10.0.0.4"], "a lone value isn't a list");
        assert_eq!(ifs[0].masks, ["255.255.252.0"]);
        assert!(ifs[0].routers.is_empty() && ifs[0].dhcp_client_id.is_none());
        assert!(!ifs[1].has_address());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn this_mac_has_a_hardware_overview() {
        let n = load("SPHardwareDataType").unwrap();
        assert!(n.iter().any(|n| n.label == "Serial Number"), "{n:?}");
        assert!(load("NotAType").is_err());
    }
}
