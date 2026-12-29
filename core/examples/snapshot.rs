//! Print what the sampler reads on this machine:
//! `cargo run -p manxmonitor-core --example snapshot`

use manxmonitor_core::{format, Sampler};

fn main() {
    let mut sampler = Sampler::new(8);
    std::thread::sleep(std::time::Duration::from_secs(1));
    let s = sampler.sample();
    println!(
        "CPU {} of {} cores",
        format::percent(s.cpu_percent),
        s.cpu_count
    );
    println!(
        "Memory {} of {} (available {}), swap {} of {}",
        format::bytes(s.mem_used),
        format::bytes(s.mem_total),
        format::bytes(s.mem_available),
        format::bytes(s.swap_used),
        format::bytes(s.swap_total)
    );
    match s.temperature_c {
        Some(t) => println!("Temperature {}", format::celsius(t)),
        None => println!("Temperature: no sensor readable"),
    }
    println!(
        "Network down {} up {}",
        format::rate(s.net_rx_per_sec),
        format::rate(s.net_tx_per_sec)
    );
    println!(
        "Disk {} of {}",
        format::bytes(s.disk_used),
        format::bytes(s.disk_total)
    );
    println!(
        "{} processes, up {}",
        s.process_count,
        format::uptime(s.uptime_secs)
    );
    for p in &s.processes {
        println!(
            "{:>7} {:<28} {:>6} {:>10}",
            p.pid,
            p.name,
            format::percent(p.cpu_percent),
            format::bytes(p.memory)
        );
    }
}
