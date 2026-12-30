//! The probes a LAN scan runs. Everything works without admin rights: the
//! system `ping`, the OS's neighbor tables (ARP and IPv6 neighbor
//! discovery), and UDP queries this process sends itself (NetBIOS, mDNS,
//! SSDP and DNS).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::dns::{self, Data};
use crate::info::run;

// ---------------------------------------------------------------------------
// Ping
// ---------------------------------------------------------------------------

/// The round-trip time in a ping's output: `time=0.321 ms`, `time<1ms`.
pub fn ping_time(text: &str) -> Option<f32> {
    let i = text.find("time=").or_else(|| text.find("time<"))?;
    let num: String = text[i + 5..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    num.parse().ok()
}

/// Ping `ip` once from the interface `iface` (its name and address).
/// Returns the round-trip time in milliseconds, or `None` for no reply.
pub fn ping(ip: Ipv4Addr, iface: &str, source: Ipv4Addr) -> Option<f32> {
    let target = ip.to_string();
    #[cfg(target_os = "macos")]
    let out = run(
        "/sbin/ping",
        &["-c", "1", "-W", "1000", "-b", iface, &target],
    );
    #[cfg(target_os = "linux")]
    let out = run("ping", &["-c", "1", "-W", "1", "-I", iface, &target]);
    #[cfg(target_os = "windows")]
    let out = run(
        "ping.exe",
        &["-n", "1", "-w", "1000", "-S", &source.to_string(), &target],
    );
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    let out: Result<String, String> = Err(String::new());
    let _ = (iface, source);
    let text = out.ok()?;
    // Windows prints a "reply" even for "Destination host unreachable";
    // only a real echo reply carries a TTL.
    let replied = text.contains("ttl=") || text.contains("TTL=");
    if !replied {
        return None;
    }
    Some(ping_time(&text).unwrap_or(0.0))
}

// ---------------------------------------------------------------------------
// Neighbor tables
// ---------------------------------------------------------------------------

/// A MAC address in the usual form: `68:7f:f0:02:8b:fc`. `None` for
/// incomplete entries and for the placeholder macOS shows when it hides them.
pub fn normalize_mac(raw: &str) -> Option<String> {
    let parts: Vec<&str> = raw.trim().split([':', '-']).collect();
    if parts.len() != 6 {
        return None;
    }
    let bytes: Vec<u8> = parts
        .iter()
        .map(|p| u8::from_str_radix(p, 16).ok())
        .collect::<Option<_>>()?;
    if bytes.iter().all(|&b| b == 0) || bytes == [2, 0, 0, 0, 0, 0] || bytes == [0xff; 6] {
        return None;
    }
    Some(
        bytes
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<Vec<_>>()
            .join(":"),
    )
}

/// What the neighbor tables know: IPv4 address -> MAC, and MAC -> the
/// IPv6 link-local address seen with it.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Neighbors {
    pub v4: Vec<(Ipv4Addr, String)>,
    pub v6_local: Vec<(String, String)>,
}

/// macOS `arp -an -i <if>`: `? (10.0.1.1) at 68:7f:f0:2:8b:fc on en11 ...`.
pub fn parse_arp_bsd(text: &str) -> Vec<(Ipv4Addr, String)> {
    text.lines()
        .filter_map(|l| {
            let ip = l.split_once('(')?.1.split_once(')')?.0.parse().ok()?;
            let mac = l.split_once(" at ")?.1.split_whitespace().next()?;
            Some((ip, normalize_mac(mac)?))
        })
        .collect()
}

/// macOS `ndp -an`: link-local neighbors of interface `iface`.
pub fn parse_ndp(text: &str, iface: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            let (addr, mac, netif) = (w.first()?, w.get(1)?, w.get(2)?);
            let (addr, scope) = addr.split_once('%').unwrap_or((addr, netif));
            let local = addr.to_ascii_lowercase().starts_with("fe80:");
            (local && *netif == iface && scope == iface)
                .then(|| Some((normalize_mac(mac)?, addr.to_string())))
                .flatten()
        })
        .collect()
}

/// Linux `ip -j neigh show dev <if>` (both address families).
pub fn parse_ip_neigh(v: &Value) -> Neighbors {
    let mut n = Neighbors::default();
    for e in v.as_array().into_iter().flatten() {
        let (Some(dst), Some(mac)) = (
            e.get("dst").and_then(Value::as_str),
            e.get("lladdr")
                .and_then(Value::as_str)
                .and_then(normalize_mac),
        ) else {
            continue;
        };
        match dst.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => n.v4.push((ip, mac)),
            Ok(IpAddr::V6(ip)) if ip.segments()[0] == 0xfe80 => n.v6_local.push((mac, dst.into())),
            _ => {}
        }
    }
    n
}

/// Windows `Get-NetNeighbor ... | ConvertTo-Json`: `IPAddress`, `LinkLayerAddress`.
pub fn parse_net_neighbor(v: &Value) -> Neighbors {
    let items: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        Value::Object(_) => vec![v],
        _ => Vec::new(),
    };
    let entries: Vec<Value> = items
        .into_iter()
        .map(|e| {
            serde_json::json!({
                "dst": e.get("IPAddress"),
                "lladdr": e.get("LinkLayerAddress"),
            })
        })
        .collect();
    parse_ip_neigh(&Value::Array(entries))
}

/// A PowerShell single-quoted string.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The neighbor tables of interface `iface`.
pub fn neighbors(iface: &str) -> Neighbors {
    #[cfg(target_os = "macos")]
    {
        Neighbors {
            v4: parse_arp_bsd(&run("/usr/sbin/arp", &["-an", "-i", iface]).unwrap_or_default()),
            v6_local: parse_ndp(&run("/usr/sbin/ndp", &["-an"]).unwrap_or_default(), iface),
        }
    }
    #[cfg(target_os = "linux")]
    {
        run("ip", &["-j", "neigh", "show", "dev", iface])
            .ok()
            .and_then(|o| serde_json::from_str(&o).ok())
            .map(|v| parse_ip_neigh(&v))
            .unwrap_or_default()
    }
    #[cfg(target_os = "windows")]
    {
        let script = format!(
            "Get-NetNeighbor -InterfaceAlias {} -ErrorAction SilentlyContinue | \
             Select-Object IPAddress,LinkLayerAddress | ConvertTo-Json -Compress",
            ps_quote(iface)
        );
        run(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", &script],
        )
        .ok()
        .and_then(|o| serde_json::from_str(&o).ok())
        .map(|v| parse_net_neighbor(&v))
        .unwrap_or_default()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = iface;
        Neighbors::default()
    }
}

/// The company a MAC address was assigned to. Randomized ("private")
/// addresses have none.
pub fn vendor(mac: &str) -> Option<String> {
    let first = u8::from_str_radix(mac.get(..2)?, 16).ok()?;
    if first & 0x02 != 0 {
        return None; // locally administered
    }
    oui_data::lookup(mac).map(|r| r.organization().trim().to_string())
}

// ---------------------------------------------------------------------------
// UDP helpers
// ---------------------------------------------------------------------------

/// A UDP socket on an ephemeral port whose multicast goes out `source`'s
/// interface.
fn udp(source: Ipv4Addr) -> Option<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    let _ = s.set_multicast_if_v4(&source);
    let _ = s.set_multicast_ttl_v4(255);
    s.bind(&SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).into())
        .ok()?;
    let s: UdpSocket = s.into();
    s.set_read_timeout(Some(Duration::from_millis(100))).ok()?;
    Some(s)
}

/// Every datagram that arrives within `wait`, with its sender.
fn collect(s: &UdpSocket, wait: Duration) -> Vec<(Ipv4Addr, Vec<u8>)> {
    let end = Instant::now() + wait;
    let mut out = Vec::new();
    let mut buf = vec![0u8; 9000];
    while Instant::now() < end {
        if let Ok((n, SocketAddr::V4(from))) = s.recv_from(&mut buf) {
            out.push((*from.ip(), buf[..n].to_vec()));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// NetBIOS
// ---------------------------------------------------------------------------

/// A NetBIOS node-status request for the wildcard name `*`.
pub fn nbstat_query(id: u16) -> Vec<u8> {
    let mut q = id.to_be_bytes().to_vec();
    q.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0x20]);
    q.extend_from_slice(b"CKAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA");
    q.extend_from_slice(&[0, 0, 0x21, 0, 1]);
    q
}

/// The computer name in a node-status reply: the first unique name with
/// suffix 0x00 (the workstation service).
pub fn nbstat_name(reply: &[u8]) -> Option<String> {
    // Header, then the 34-byte encoded name, type, class, TTL, length.
    let names_at = 12 + 34 + 2 + 2 + 4 + 2;
    let count = *reply.get(names_at)? as usize;
    (0..count).find_map(|i| {
        let e = reply.get(names_at + 1 + i * 18..names_at + 1 + (i + 1) * 18)?;
        let (suffix, group) = (e[15], e[16] & 0x80 != 0);
        let name = String::from_utf8_lossy(&e[..15]).trim().to_string();
        (suffix == 0 && !group && !name.is_empty()).then_some(name)
    })
}

/// Ask every host for its NetBIOS name (Windows, Samba, some NAS boxes).
pub fn netbios(hosts: &[Ipv4Addr], source: Ipv4Addr) -> HashMap<Ipv4Addr, String> {
    let Some(s) = udp(source) else {
        return HashMap::new();
    };
    for (i, ip) in hosts.iter().enumerate() {
        let _ = s.send_to(&nbstat_query(i as u16), (*ip, 137));
    }
    collect(&s, Duration::from_millis(1500))
        .into_iter()
        .filter_map(|(ip, pkt)| Some((ip, nbstat_name(&pkt)?)))
        .collect()
}

// ---------------------------------------------------------------------------
// Reverse DNS
// ---------------------------------------------------------------------------

/// Ask the DNS server `server` for each host's name.
pub fn reverse_dns(
    hosts: &[Ipv4Addr],
    server: Ipv4Addr,
    source: Ipv4Addr,
) -> HashMap<Ipv4Addr, String> {
    let Some(s) = udp(source) else {
        return HashMap::new();
    };
    for (i, ip) in hosts.iter().enumerate() {
        let q = dns::query(i as u16, &[(&dns::reverse_name(*ip), dns::TYPE_PTR)]);
        let _ = s.send_to(&q, (server, 53));
    }
    let mut out = HashMap::new();
    for (_, pkt) in collect(&s, Duration::from_millis(1500)) {
        let Some(r) = dns::parse(&pkt) else { continue };
        for rec in r.records {
            if let (Some(ip), Data::Ptr(name)) = (dns::ip_of_reverse(&rec.name), rec.data) {
                out.entry(ip).or_insert(name);
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// mDNS
// ---------------------------------------------------------------------------

/// The service types browsed for device names and models.
pub const MDNS_SERVICES: &[&str] = &[
    "_ndi._tcp.local",
    "_device-info._tcp.local",
    "_airplay._tcp.local",
    "_raop._tcp.local",
    "_googlecast._tcp.local",
    "_companion-link._tcp.local",
    "_hap._tcp.local",
    "_ipp._tcp.local",
    "_printer._tcp.local",
    "_smb._tcp.local",
];

/// How much an identification is worth: higher wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    Printer = 1,
    Accessory = 2,
    DeviceInfo = 3,
    Model = 4,
    Cast = 5,
    Ndi = 6,
}

/// What mDNS says about one host.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct MdnsHost {
    /// Its `.local` host name.
    pub name: Option<String>,
    /// A name the owner gave it (`Bedroom Apple TV`).
    pub friendly: Option<String>,
    /// The best identification found, and how good it is.
    pub id: Option<(Rank, String)>,
}

/// Marketing names for Apple model codes seen on home networks.
fn apple_model(code: &str) -> Option<&'static str> {
    Some(match code {
        "AppleTV5,3" => "Apple TV HD",
        "AppleTV6,2" => "Apple TV 4K",
        "AppleTV11,1" => "Apple TV 4K (2nd generation)",
        "AppleTV14,1" => "Apple TV 4K (3rd generation)",
        "AudioAccessory1,1" | "AudioAccessory1,2" => "HomePod",
        "AudioAccessory5,1" => "HomePod mini",
        "AudioAccessory6,1" => "HomePod (2nd generation)",
        "AirPort10,115" => "AirPort Express",
        _ => return None,
    })
}

fn model_name(code: &str) -> String {
    match apple_model(code) {
        Some(n) => n.to_string(),
        None => code.to_string(),
    }
}

/// The part of an instance name before its service: `Bedroom._airplay._tcp.local`
/// is ("Bedroom", "_airplay._tcp.local").
fn split_instance(name: &str) -> Option<(&str, &str)> {
    let name = name.trim_end_matches('.');
    MDNS_SERVICES.iter().find_map(|svc| {
        let inst = name.strip_suffix(svc)?.strip_suffix('.')?;
        Some((inst, *svc))
    })
}

fn offer(h: &mut MdnsHost, rank: Rank, text: &str) {
    let text = text.trim();
    if text.is_empty() || h.id.as_ref().is_some_and(|(r, _)| *r >= rank) {
        return;
    }
    h.id = Some((rank, text.to_string()));
}

/// Read mDNS replies into what each host is called and what it is.
/// `from` is each packet's sender, used when a reply doesn't say whose
/// address a record belongs to.
pub fn read_mdns(packets: &[(Ipv4Addr, Vec<u8>)]) -> HashMap<Ipv4Addr, MdnsHost> {
    let mut out: HashMap<Ipv4Addr, MdnsHost> = HashMap::new();
    for (from, pkt) in packets {
        let Some(reply) = dns::parse(pkt) else {
            continue;
        };
        // Within one reply: host name -> address, instance -> host name.
        let mut addr: HashMap<String, Ipv4Addr> = HashMap::new();
        let mut target: HashMap<String, String> = HashMap::new();
        for r in &reply.records {
            match &r.data {
                Data::A(ip) => {
                    addr.insert(r.name.to_lowercase(), *ip);
                }
                Data::Srv { target: t, .. } => {
                    target.insert(r.name.to_lowercase(), t.to_lowercase());
                }
                _ => {}
            }
        }
        let owner = |instance: &str| -> Ipv4Addr {
            target
                .get(&instance.to_lowercase())
                .and_then(|t| addr.get(t))
                .copied()
                .unwrap_or(*from)
        };
        for (host, ip) in &addr {
            let h = out.entry(*ip).or_default();
            h.name.get_or_insert_with(|| host.clone());
        }
        for r in &reply.records {
            match &r.data {
                Data::Ptr(name) => {
                    if let Some(ip) = dns::ip_of_reverse(&r.name) {
                        out.entry(ip).or_default().name = Some(name.clone());
                    } else if let Some((inst, svc)) = split_instance(name) {
                        let h = out.entry(owner(name)).or_default();
                        if svc == "_ndi._tcp.local" {
                            offer(h, Rank::Ndi, inst);
                        } else if !matches!(svc, "_raop._tcp.local" | "_smb._tcp.local") {
                            h.friendly.get_or_insert_with(|| inst.to_string());
                        }
                    }
                }
                Data::Txt(items) => {
                    let Some((_, svc)) = split_instance(&r.name) else {
                        continue;
                    };
                    let h = out.entry(owner(&r.name)).or_default();
                    let v = |k| dns::txt_value(items, k);
                    match svc {
                        "_googlecast._tcp.local" => {
                            if let Some(m) = v("md") {
                                offer(h, Rank::Cast, m);
                            }
                            if let Some(f) = v("fn") {
                                h.friendly = Some(f.to_string());
                            }
                        }
                        "_airplay._tcp.local" | "_device-info._tcp.local" => {
                            let rank = if svc.starts_with("_airplay") {
                                Rank::Model
                            } else {
                                Rank::DeviceInfo
                            };
                            if let Some(m) = v("model") {
                                offer(h, rank, &model_name(m));
                            }
                        }
                        "_raop._tcp.local" => {
                            if let Some(m) = v("am") {
                                offer(h, Rank::Model, &model_name(m));
                            }
                        }
                        "_hap._tcp.local" => {
                            if let Some(m) = v("md") {
                                offer(h, Rank::Accessory, m);
                            }
                        }
                        "_ipp._tcp.local" | "_printer._tcp.local" => {
                            if let Some(m) = v("ty").or_else(|| v("product")) {
                                offer(h, Rank::Printer, m.trim_matches(['(', ')']));
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Ask mDNS for each host's name (reverse lookups) and browse the
/// services that name and identify devices. Replies come back to this
/// socket's port as "legacy unicast" replies (RFC 6762, section 6.7).
pub fn mdns(hosts: &[Ipv4Addr], source: Ipv4Addr) -> HashMap<Ipv4Addr, MdnsHost> {
    let Some(s) = udp(source) else {
        return HashMap::new();
    };
    let group = (Ipv4Addr::new(224, 0, 0, 251), 5353);
    let browse: Vec<(&str, u16)> = MDNS_SERVICES.iter().map(|s| (*s, dns::TYPE_PTR)).collect();
    for round in 0..2 {
        let _ = s.send_to(&dns::query(0, &browse), group);
        for ip in hosts {
            let name = dns::reverse_name(*ip);
            let _ = s.send_to(&dns::query(0, &[(&name, dns::TYPE_PTR)]), group);
        }
        if round == 0 {
            std::thread::sleep(Duration::from_millis(300));
        }
    }
    let mut packets = collect(&s, Duration::from_millis(2000));
    // Browsing found instances; ask for their TXT and SRV records too,
    // since not every responder sends them along.
    let mut follow: Vec<String> = Vec::new();
    for (_, pkt) in &packets {
        for r in dns::parse(pkt).map(|r| r.records).unwrap_or_default() {
            if let Data::Ptr(name) = r.data {
                if split_instance(&name).is_some() && !follow.contains(&name) {
                    follow.push(name);
                }
            }
        }
    }
    for chunk in follow.chunks(8) {
        let qs: Vec<(&str, u16)> = chunk
            .iter()
            .flat_map(|n| [(n.as_str(), dns::TYPE_TXT), (n.as_str(), dns::TYPE_SRV)])
            .collect();
        let _ = s.send_to(&dns::query(0, &qs), group);
    }
    if !follow.is_empty() {
        packets.extend(collect(&s, Duration::from_millis(1200)));
    }
    read_mdns(&packets)
}

// ---------------------------------------------------------------------------
// SSDP / UPnP
// ---------------------------------------------------------------------------

/// The `LOCATION` header of an SSDP reply.
pub fn ssdp_location(reply: &str) -> Option<String> {
    reply.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case("location")
            .then(|| v.trim().to_string())
    })
}

/// The text of the first `<tag>` in an XML document.
pub fn xml_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find('<')?;
    let t = xml[start..end]
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'");
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// What a UPnP device description says it is: its friendly name, or its
/// model when it has none.
pub fn upnp_identity(xml: &str) -> Option<String> {
    let friendly = xml_text(xml, "friendlyName");
    let model = xml_text(xml, "modelName");
    match (friendly, model) {
        (Some(f), _) if !f.starts_with("uuid:") => Some(f),
        (_, Some(m)) => Some(m),
        _ => None,
    }
}

/// GET a device description, only from the device that offered it.
fn fetch_description(url: &str, device: Ipv4Addr) -> Option<String> {
    let rest = url.strip_prefix("http://")?;
    let (hostport, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (hostport, 80),
    };
    if host.parse::<Ipv4Addr>().ok()? != device {
        return None;
    }
    let addr = SocketAddr::V4(SocketAddrV4::new(device, port));
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(800)).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(1500))).ok()?;
    let req = format!("GET /{path} HTTP/1.0\r\nHost: {hostport}\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).ok()?;
    let mut body = Vec::new();
    let _ = s.take(256 * 1024).read_to_end(&mut body);
    Some(String::from_utf8_lossy(&body).into_owned())
}

/// Ask UPnP devices to announce themselves, and read what each one is.
pub fn ssdp(hosts: &[Ipv4Addr], source: Ipv4Addr) -> HashMap<Ipv4Addr, String> {
    let Some(s) = udp(source) else {
        return HashMap::new();
    };
    let search = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\n\
                  MAN: \"ssdp:discover\"\r\nMX: 1\r\nST: ssdp:all\r\n\r\n";
    for _ in 0..2 {
        let _ = s.send_to(search.as_bytes(), (Ipv4Addr::new(239, 255, 255, 250), 1900));
    }
    let mut locations: HashMap<Ipv4Addr, Vec<String>> = HashMap::new();
    for (ip, pkt) in collect(&s, Duration::from_millis(2000)) {
        if !hosts.contains(&ip) {
            continue;
        }
        if let Some(loc) = ssdp_location(&String::from_utf8_lossy(&pkt)) {
            let list = locations.entry(ip).or_default();
            if !list.contains(&loc) && list.len() < 3 {
                list.push(loc);
            }
        }
    }
    let handles: Vec<_> = locations
        .into_iter()
        .map(|(ip, locs)| {
            std::thread::spawn(move || {
                let id = locs
                    .iter()
                    .find_map(|l| upnp_identity(&fetch_description(l, ip)?));
                (ip, id)
            })
        })
        .collect();
    handles
        .into_iter()
        .filter_map(|h| h.join().ok())
        .filter_map(|(ip, id)| Some((ip, id?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::dns::tests::{name_bytes, reply, txt_bytes};
    use super::*;

    #[test]
    fn ping_output_gives_the_round_trip_time() {
        let mac = "64 bytes from 10.0.1.1: icmp_seq=0 ttl=64 time=0.321 ms";
        assert_eq!(ping_time(mac), Some(0.321));
        let win = "Reply from 10.0.1.1: bytes=32 time<1ms TTL=64";
        assert_eq!(ping_time(win), Some(1.0));
        assert_eq!(ping_time("Request timed out."), None);
    }

    #[test]
    fn macs_are_normalized_and_placeholders_dropped() {
        assert_eq!(
            normalize_mac("68:7f:f0:2:8b:fc").as_deref(),
            Some("68:7f:f0:02:8b:fc")
        );
        assert_eq!(
            normalize_mac("68-7F-F0-02-8B-FC").as_deref(),
            Some("68:7f:f0:02:8b:fc")
        );
        assert_eq!(normalize_mac("(incomplete)"), None);
        assert_eq!(normalize_mac("2:0:0:0:0:0"), None, "hidden by macOS");
        assert_eq!(normalize_mac("ff:ff:ff:ff:ff:ff"), None);
    }

    #[test]
    fn neighbor_tables_parse() {
        let arp = "? (10.0.1.1) at 68:7f:f0:2:8b:fc on en11 ifscope [ethernet]\n\
                   ? (10.0.1.9) at (incomplete) on en11 ifscope [ethernet]\n\
                   ? (10.0.1.255) at ff:ff:ff:ff:ff:ff on en11 ifscope [ethernet]\n";
        assert_eq!(
            parse_arp_bsd(arp),
            [(Ipv4Addr::new(10, 0, 1, 1), "68:7f:f0:02:8b:fc".to_string())]
        );
        let ndp = "Neighbor                    Linklayer Address  Netif Expire    St Flgs Prbs\n\
                   fe80::6a7f:f0ff:fe02:8bfc%en11 68:7f:f0:2:8b:fc en11 23h59m S R\n\
                   fe80::1%en0               90:9a:4a:6b:af:51  en0  1s       R\n\
                   fd0e::5                   68:7f:f0:2:8b:fc   en11 1s       R\n";
        assert_eq!(
            parse_ndp(ndp, "en11"),
            [(
                "68:7f:f0:02:8b:fc".to_string(),
                "fe80::6a7f:f0ff:fe02:8bfc".to_string()
            )]
        );
        let linux = serde_json::json!([
            {"dst": "192.168.1.1", "lladdr": "aa:bb:cc:dd:ee:01", "state": ["REACHABLE"]},
            {"dst": "192.168.1.7", "state": ["FAILED"]},
            {"dst": "fe80::1", "lladdr": "aa:bb:cc:dd:ee:01", "state": ["STALE"]},
            {"dst": "2001:db8::1", "lladdr": "aa:bb:cc:dd:ee:01"}
        ]);
        let n = parse_ip_neigh(&linux);
        assert_eq!(
            n.v4,
            [(Ipv4Addr::new(192, 168, 1, 1), "aa:bb:cc:dd:ee:01".into())]
        );
        assert_eq!(n.v6_local, [("aa:bb:cc:dd:ee:01".into(), "fe80::1".into())]);
        let win = serde_json::json!({"IPAddress": "192.168.1.1", "LinkLayerAddress": "AA-BB-CC-DD-EE-01"});
        assert_eq!(
            parse_net_neighbor(&win).v4.len(),
            1,
            "one neighbor is an object"
        );
        assert_eq!(ps_quote("it's"), "'it''s'");
    }

    #[test]
    fn vendors_come_from_the_ieee_registry() {
        assert_eq!(
            vendor("00:00:00:11:22:33").as_deref(),
            Some("XEROX CORPORATION")
        );
        assert_eq!(
            vendor("5a:eb:1c:6c:ed:6e"),
            None,
            "a private (random) address"
        );
    }

    #[test]
    fn netbios_node_status_replies_give_the_computer_name() {
        let q = nbstat_query(3);
        assert_eq!(q.len(), 50);
        let mut r = vec![0, 3, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        r.extend_from_slice(&q[12..12 + 34]);
        r.extend_from_slice(&[0, 0x21, 0, 1, 0, 0, 0, 0, 0, 0]);
        r.push(3);
        let entry = |name: &str, suffix: u8, flags: u8| {
            let mut e = format!("{name:<15}").into_bytes();
            e.push(suffix);
            e.extend_from_slice(&[flags, 0]);
            e
        };
        r.extend(entry("WORKGROUP", 0x00, 0x80)); // a group name
        r.extend(entry("NAS-DOWNSTAIRS", 0x20, 0));
        r.extend(entry("NAS-DOWNSTAIRS", 0x00, 0));
        assert_eq!(nbstat_name(&r).as_deref(), Some("NAS-DOWNSTAIRS"));
        assert_eq!(nbstat_name(&r[..40]), None);
    }

    #[test]
    fn mdns_replies_name_and_identify_hosts() {
        let tv = Ipv4Addr::new(10, 0, 1, 10);
        let speaker = Ipv4Addr::new(10, 0, 1, 44);
        let mut srv = vec![0, 0, 0, 0, 0x1b, 0x58];
        srv.extend(name_bytes("Kitchen-Speaker.local"));
        let packets = vec![
            (
                tv,
                reply(
                    0,
                    &[
                        (
                            "10.1.0.10.in-addr.arpa",
                            dns::TYPE_PTR,
                            name_bytes("Bedroom-TV.local"),
                        ),
                        (
                            "_airplay._tcp.local",
                            dns::TYPE_PTR,
                            name_bytes("Bedroom Apple TV._airplay._tcp.local"),
                        ),
                        (
                            "Bedroom Apple TV._airplay._tcp.local",
                            dns::TYPE_TXT,
                            txt_bytes(&["model=AppleTV14,1"]),
                        ),
                    ],
                ),
            ),
            // A sleep proxy answering for the speaker: its records say whose they are.
            (
                tv,
                reply(
                    0,
                    &[
                        (
                            "_googlecast._tcp.local",
                            dns::TYPE_PTR,
                            name_bytes("Kitchen-abc._googlecast._tcp.local"),
                        ),
                        ("Kitchen-abc._googlecast._tcp.local", dns::TYPE_SRV, srv),
                        ("Kitchen-Speaker.local", dns::TYPE_A, vec![10, 0, 1, 44]),
                        (
                            "Kitchen-abc._googlecast._tcp.local",
                            dns::TYPE_TXT,
                            txt_bytes(&["md=Google Home Mini", "fn=Kitchen"]),
                        ),
                    ],
                ),
            ),
            (
                tv,
                reply(
                    0,
                    &[(
                        "_ndi._tcp.local",
                        dns::TYPE_PTR,
                        name_bytes("STUDIO-PC (Camera 1)._ndi._tcp.local"),
                    )],
                ),
            ),
        ];
        let m = read_mdns(&packets);
        let t = &m[&tv];
        assert_eq!(t.name.as_deref(), Some("Bedroom-TV.local"));
        assert_eq!(t.friendly.as_deref(), Some("Bedroom Apple TV"));
        assert_eq!(
            t.id,
            Some((Rank::Ndi, "STUDIO-PC (Camera 1)".into())),
            "NDI outranks the model"
        );
        let s = &m[&speaker];
        assert_eq!(s.name.as_deref(), Some("kitchen-speaker.local"));
        assert_eq!(s.friendly.as_deref(), Some("Kitchen"));
        assert_eq!(s.id, Some((Rank::Cast, "Google Home Mini".into())));
        assert_eq!(model_name("AppleTV14,1"), "Apple TV 4K (3rd generation)");
        assert_eq!(model_name("Mac14,2"), "Mac14,2");
    }

    #[test]
    fn upnp_descriptions_identify_devices() {
        let reply = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\n\
                     Location: http://10.0.1.15:9197/dmr\r\nST: upnp:rootdevice\r\n\r\n";
        assert_eq!(
            ssdp_location(reply).as_deref(),
            Some("http://10.0.1.15:9197/dmr")
        );
        let xml = "<root><device><friendlyName>Samsung 8 Series (55) &amp; more</friendlyName>\
                   <modelName>UN55NU8000</modelName></device></root>";
        assert_eq!(
            upnp_identity(xml).as_deref(),
            Some("Samsung 8 Series (55) & more")
        );
        let nameless = "<device><friendlyName>uuid:1234</friendlyName><modelName>deco BE25</modelName></device>";
        assert_eq!(upnp_identity(nameless).as_deref(), Some("deco BE25"));
        assert_eq!(upnp_identity("<device/>"), None);
        // A description is only fetched from the device that offered it.
        assert_eq!(
            fetch_description("http://10.0.1.99/desc.xml", Ipv4Addr::new(10, 0, 1, 15)),
            None
        );
        assert_eq!(
            fetch_description("https://10.0.1.15/desc.xml", Ipv4Addr::new(10, 0, 1, 15)),
            None
        );
    }
}
