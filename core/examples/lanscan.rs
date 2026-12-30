//! Scan a LAN from the command line:
//! `cargo run -p manxmonitor-core --example lanscan -- [interface]`
use manxmonitor_core::{info, lanscan};

fn main() {
    let want = std::env::args().nth(1);
    let ifs = info::active_interfaces().expect("interfaces");
    let iface = ifs
        .into_iter()
        .filter(|i| !i.ipv4.is_empty())
        .find(|i| want.as_ref().map_or(true, |w| &i.name == w))
        .expect("no such interface");
    let (ip, mask) = lanscan::ipv4_of(&iface).unwrap();
    let (from, to) = lanscan::default_range(ip, mask);
    let t0 = std::time::Instant::now();
    let cfg = lanscan::ScanConfig { iface, from, to };
    let note = lanscan::scan(&cfg, |hosts, status| {
        if status.is_empty() {
            for h in hosts {
                let ping = match h.ping {
                    lanscan::Ping::Reply(ms) => format!("{ms:.1}ms"),
                    lanscan::Ping::NoReply => "-".into(),
                };
                let cols: Vec<String> = lanscan::Column::ALL.iter().map(|c| c.text(h)).collect();
                println!(
                    "{:<15} {:>7} {}",
                    cols[0],
                    ping,
                    cols[1..]
                        .iter()
                        .filter(|c| !c.is_empty())
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(" | ")
                );
            }
        } else {
            eprintln!(
                "[{:.1}s] {status} ({} hosts)",
                t0.elapsed().as_secs_f32(),
                hosts.len()
            );
        }
    });
    if let Some(n) = note {
        eprintln!("note: {n}");
    }
    eprintln!("done in {:.1}s", t0.elapsed().as_secs_f32());
}
