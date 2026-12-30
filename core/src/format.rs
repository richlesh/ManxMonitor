//! Short strings for the numbers the UI shows.

/// A size in bytes with a binary unit, like Activity Monitor: `1.1 MB`,
/// `4.3 GB`. Below 1 KB it is whole bytes: `512 B`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if n < 1024 {
        return format!("{n} B");
    }
    let mut value = n as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// A transfer rate: `22.0 KB/s`.
pub fn rate(bytes_per_sec: u64) -> String {
    format!("{}/s", bytes(bytes_per_sec))
}

/// A percentage with one decimal: `5.5%`.
pub fn percent(value: f32) -> String {
    let v = if value.is_finite() { value } else { 0.0 };
    format!("{v:.1}%")
}

/// A temperature in degrees Celsius: `63.0 °C`.
pub fn celsius(value: f32) -> String {
    format!("{value:.1} °C")
}

/// A power draw: `850 mW` below a watt, else `1.7 W`.
pub fn watts(value: f32) -> String {
    let v = if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    };
    if v < 1.0 {
        format!("{:.0} mW", v * 1000.0)
    } else {
        format!("{v:.1} W")
    }
}

/// A time span: `45s`, `12m 5s`, `3h 4m`, `2d 3h`.
pub fn uptime(secs: u64) -> String {
    let (d, h, m, s) = (secs / 86_400, secs / 3600 % 24, secs / 60 % 60, secs % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {s}s")
    } else {
        format!("{s}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_reads_in_milliwatts_below_a_watt() {
        assert_eq!(watts(0.0246), "25 mW");
        assert_eq!(watts(1.7285), "1.7 W");
        assert_eq!(watts(f32::NAN), "0 mW");
        assert_eq!(watts(-1.0), "0 mW");
    }

    #[test]
    fn sizes_use_binary_units() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1024), "1.0 KB");
        assert_eq!(bytes(1_153_434), "1.1 MB");
        assert_eq!(bytes(4_617_089_843), "4.3 GB");
        assert_eq!(bytes(u64::MAX), "16777216.0 TB");
    }

    #[test]
    fn rates_percentages_and_temperatures() {
        assert_eq!(rate(22_528), "22.0 KB/s");
        assert_eq!(percent(5.54), "5.5%");
        assert_eq!(percent(f32::NAN), "0.0%");
        assert_eq!(celsius(63.0), "63.0 °C");
    }

    #[test]
    fn uptimes_show_the_two_biggest_units() {
        assert_eq!(uptime(0), "0s");
        assert_eq!(uptime(45), "45s");
        assert_eq!(uptime(725), "12m 5s");
        assert_eq!(uptime(3 * 3600 + 4 * 60 + 9), "3h 4m");
        assert_eq!(uptime(2 * 86_400 + 3 * 3600), "2d 3h");
    }
}
