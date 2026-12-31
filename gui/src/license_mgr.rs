//! ManxMonitor's settings and license check, on top of GlowingCatRustKit.
//!
//! The kit keeps the shared part of the settings file (license, use counter,
//! theme, font size) and the license-key scheme; [`Prefs`] holds
//! ManxMonitor's own settings. Both are stored together in
//! `~/.config/glowingcat/manxmonitor-settings.json`.

use glowingcat_rust_kit as kit;
use serde::{Deserialize, Serialize};

use manxmonitor_core::lanscan::{self, Column};
use manxmonitor_core::procs;
use std::collections::BTreeMap;

use crate::license::LICENSE_SALT;

/// The settings file: the kit's shared fields plus [`Prefs`].
pub type Settings = kit::Settings<Prefs>;

/// The donation splash shows on every this-many starts (unlicensed users):
/// every start.
pub const NAG_EVERY: u64 = 1;

/// The donation splash also shows on every this-many page switches
/// (unlicensed users).
pub const NAG_EVERY_SWITCHES: u64 = 10;

/// The choices for how often the page updates, in milliseconds.
pub const INTERVALS_MS: [u64; 3] = [1000, 2000, 5000];
/// The choices for how many processes the table shows.
pub const TOP_COUNTS: [usize; 3] = [5, 10, 20];

/// The expected 16-character license key for an email address.
#[cfg(test)]
pub fn expected_key(email: &str) -> String {
    kit::license::expected_key(LICENSE_SALT, email)
}

/// Show a key as `XXXX-XXXX-XXXX-XXXX`.
pub fn format_key(raw: &str) -> String {
    kit::license::format_key(raw)
}

/// A key without dashes or spaces, uppercased.
pub fn normalize_key(key: &str) -> String {
    kit::license::normalize_key(key)
}

/// Whether `key` is a valid ManxMonitor license for `email`.
pub fn is_valid(key: &str, email: &str) -> bool {
    kit::license::is_valid(LICENSE_SALT, key, email)
}

/// ManxMonitor's own settings, stored next to the kit's in the same file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prefs {
    /// The name of the color scheme (see `schemes.rs`).
    #[serde(default = "default_scheme")]
    pub color_scheme: String,
    /// How often the page updates, in milliseconds (one of [`INTERVALS_MS`]).
    #[serde(default = "default_interval")]
    pub refresh_ms: u64,
    /// How many processes the table shows (one of [`TOP_COUNTS`]).
    #[serde(default = "default_top")]
    pub top_n: usize,
    /// The Network page's columns, left to right, by id (see
    /// `manxmonitor_core::lanscan::Column::id`).
    #[serde(default = "default_lan_columns")]
    pub lan_columns: Vec<String>,
    /// The column the Network page is sorted by, and which way.
    #[serde(default = "default_lan_sort")]
    pub lan_sort: String,
    #[serde(default)]
    pub lan_sort_descending: bool,
    /// Widths of the Network page's columns the user has resized, in rem,
    /// by column id.
    #[serde(default)]
    pub lan_widths: BTreeMap<String, f32>,
    /// The Processes page's columns, left to right, by id (see
    /// `manxmonitor_core::procs::Column::id`).
    #[serde(default = "default_proc_columns")]
    pub proc_columns: Vec<String>,
    /// The column the Processes page is sorted by, and which way.
    #[serde(default = "default_proc_sort")]
    pub proc_sort: String,
    #[serde(default)]
    pub proc_sort_descending: bool,
    /// Widths of the Processes page's columns the user has resized, in rem.
    #[serde(default)]
    pub proc_widths: BTreeMap<String, f32>,
    /// Where the window was and how big, restored on the next start.
    #[serde(default)]
    pub window: Option<crate::placement::Placement>,
    /// Show the menu-bar / system-tray icon.
    #[serde(default)]
    pub tray_enabled: bool,
    /// What the tray icon shows: a `TrayMode` id.
    #[serde(default = "default_tray_mode")]
    pub tray_mode: String,
}

fn default_tray_mode() -> String {
    crate::tray_render::TrayMode::CpuGraph.id().to_string()
}

/// The narrowest and widest a resized column can be, in rem.
pub const MIN_COLUMN_WIDTH: f32 = 2.5;
pub const MAX_COLUMN_WIDTH: f32 = 60.0;

/// Keep only known columns and widths in range.
fn clean_widths(widths: &mut BTreeMap<String, f32>, known: impl Fn(&str) -> bool) {
    widths.retain(|id, w| known(id) && w.is_finite());
    for w in widths.values_mut() {
        *w = w.clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
    }
}

fn default_proc_columns() -> Vec<String> {
    procs::Column::ALL
        .iter()
        .map(|c| c.id().to_string())
        .collect()
}

fn default_proc_sort() -> String {
    procs::Column::Name.id().to_string()
}

fn default_lan_columns() -> Vec<String> {
    Column::ALL.iter().map(|c| c.id().to_string()).collect()
}

fn default_lan_sort() -> String {
    Column::Ipv4.id().to_string()
}

fn default_scheme() -> String {
    crate::schemes::SCHEMES[0].name.to_string()
}

fn default_interval() -> u64 {
    INTERVALS_MS[0]
}

fn default_top() -> usize {
    TOP_COUNTS[TOP_COUNTS.len() - 1]
}

impl kit::AppSettings for Prefs {
    const SLUG: &'static str = "manxmonitor";
    const LICENSE_SALT: &'static str = LICENSE_SALT;

    /// Snap hand-edited values to the choices the Settings dialog offers.
    fn sanitize(&mut self) {
        self.color_scheme = crate::schemes::SCHEMES[crate::schemes::index_of(&self.color_scheme)]
            .name
            .to_string();
        self.refresh_ms = INTERVALS_MS[interval_index(self.refresh_ms)];
        self.top_n = TOP_COUNTS[top_index(self.top_n)];
        self.lan_columns = lanscan::column_order(&self.lan_columns)
            .iter()
            .map(|c| c.id().to_string())
            .collect();
        if Column::from_id(&self.lan_sort).is_none() {
            self.lan_sort = default_lan_sort();
        }
        self.proc_columns = procs::column_order(&self.proc_columns)
            .iter()
            .map(|c| c.id().to_string())
            .collect();
        if procs::Column::from_id(&self.proc_sort).is_none() {
            self.proc_sort = default_proc_sort();
        }
        if crate::tray_render::TrayMode::from_id(&self.tray_mode).is_none() {
            self.tray_mode = default_tray_mode();
        }
        clean_widths(&mut self.lan_widths, |id| Column::from_id(id).is_some());
        clean_widths(&mut self.proc_widths, |id| {
            procs::Column::from_id(id).is_some()
        });
    }
}

/// The position in [`INTERVALS_MS`] of the choice nearest to `ms`.
pub fn interval_index(ms: u64) -> usize {
    (0..INTERVALS_MS.len())
        .min_by_key(|&i| INTERVALS_MS[i].abs_diff(ms))
        .unwrap_or(0)
}

/// The position in [`TOP_COUNTS`] of the choice nearest to `n`.
pub fn top_index(n: usize) -> usize {
    (0..TOP_COUNTS.len())
        .min_by_key(|&i| TOP_COUNTS[i].abs_diff(n))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_tray_mode_goes_back_to_the_cpu_graph() {
        let mut s = Settings::from_json(r#"{"tray_enabled": true, "tray_mode": "gpu-led"}"#);
        assert!(s.tray_enabled);
        assert_eq!(s.tray_mode, "gpu-led");
        s.tray_mode = "bogus".into();
        kit::AppSettings::sanitize(&mut *s);
        assert_eq!(s.tray_mode, "cpu-graph");
    }

    #[test]
    fn the_splash_shows_on_every_start_until_licensed() {
        let mut s = Settings::from_json("{}");
        for _ in 0..3 {
            assert!(s.register_use(NAG_EVERY));
        }
        s.license_email = "someone@example.com".into();
        s.license_key = expected_key(&s.license_email);
        assert!(!s.register_use(NAG_EVERY));
    }

    #[test]
    fn an_empty_settings_file_gives_the_defaults() {
        let s = Settings::from_json("{}");
        assert_eq!(s.color_scheme, "Neon");
        assert_eq!(s.refresh_ms, 1000);
        assert_eq!(s.top_n, 20);
        assert!(s.theme_is_dark());
    }

    #[test]
    fn odd_values_are_snapped_to_the_dialogs_choices() {
        let s =
            Settings::from_json(r#"{"color_scheme": "ocean", "refresh_ms": 1800, "top_n": 12}"#);
        assert_eq!(s.color_scheme, "Ocean");
        assert_eq!(s.refresh_ms, 2000);
        assert_eq!(s.top_n, 10);
        let s = Settings::from_json(r#"{"color_scheme": "Plaid", "refresh_ms": 0, "top_n": 99}"#);
        assert_eq!(s.color_scheme, "Neon");
        assert_eq!(s.refresh_ms, 1000);
        assert_eq!(s.top_n, 20);
    }

    #[test]
    fn the_network_columns_and_sort_are_kept_whole() {
        let s = Settings::from_json("{}");
        assert_eq!(s.lan_columns[0], "ipv4");
        assert_eq!(s.lan_columns.len(), 9);
        assert_eq!(
            (s.lan_sort.as_str(), s.lan_sort_descending),
            ("ipv4", false)
        );
        let s = Settings::from_json(
            r#"{"lan_columns": ["vendor", "nope", "ipv4"], "lan_sort": "x", "lan_sort_descending": true}"#,
        );
        assert_eq!(&s.lan_columns[..2], ["vendor", "ipv4"]);
        assert_eq!(s.lan_columns.len(), 9, "unknown dropped, missing added");
        assert_eq!(s.lan_sort, "ipv4");
        assert!(s.lan_sort_descending);
    }

    #[test]
    fn the_process_columns_and_sort_are_kept_whole() {
        let s = Settings::from_json("{}");
        assert_eq!(s.proc_columns.len(), 8);
        assert_eq!(
            (s.proc_sort.as_str(), s.proc_sort_descending),
            ("name", false)
        );
        let s = Settings::from_json(r#"{"proc_columns": ["cpu", "zzz"], "proc_sort": "zzz"}"#);
        assert_eq!(s.proc_columns[0], "cpu");
        assert_eq!(s.proc_columns.len(), 8);
        assert_eq!(s.proc_sort, "name");
    }

    #[test]
    fn column_widths_are_kept_in_range_and_unknown_ones_dropped() {
        let s = Settings::from_json(
            r#"{"lan_widths": {"vendor": 20.5, "mac": 0.5, "bogus": 9},
                "proc_widths": {"name": 999, "pid": 7}}"#,
        );
        assert_eq!(s.lan_widths.get("vendor"), Some(&20.5));
        assert_eq!(s.lan_widths.get("mac"), Some(&MIN_COLUMN_WIDTH));
        assert!(!s.lan_widths.contains_key("bogus"));
        assert_eq!(s.proc_widths.get("name"), Some(&MAX_COLUMN_WIDTH));
        assert!(Settings::from_json("{}").proc_widths.is_empty());
    }

    #[test]
    fn the_prefs_are_saved_with_the_kits_fields() {
        let s = Settings::from_json(r#"{"theme": "Light", "color_scheme": "Amber"}"#);
        let saved: serde_json::Value = serde_json::from_str(&s.to_json().unwrap()).unwrap();
        assert_eq!(saved["theme"], "Light");
        assert_eq!(saved["color_scheme"], "Amber");
        assert_eq!(saved["refresh_ms"], 1000);
    }

    #[test]
    fn the_license_uses_this_apps_salt() {
        let email = "user@example.com";
        let key = format_key(&expected_key(email));
        assert!(is_valid(&key, email));
        assert!(is_valid(&normalize_key(&key), "  User@Example.com "));
        assert!(!is_valid("0000-0000-0000-0000", email));
    }

    #[test]
    fn settings_are_kept_in_the_glowingcat_config_folder() {
        let home = std::env::temp_dir().join(format!("manxmonitor-kit-{}", std::process::id()));
        kit::paths::set_home_for_thread(Some(home.clone()));
        assert_eq!(
            Settings::path(),
            home.join(".config/glowingcat/manxmonitor-settings.json")
        );
        kit::paths::set_home_for_thread(None);
        let _ = std::fs::remove_dir_all(&home);
    }
}
