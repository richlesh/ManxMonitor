//! ManxMonitor's settings and license check, on top of GlowingCatRustKit.
//!
//! The kit keeps the shared part of the settings file (license, use counter,
//! theme, font size) and the license-key scheme; [`Prefs`] holds
//! ManxMonitor's own settings. Both are stored together in
//! `~/.config/glowingcat/manxmonitor-settings.json`.

use glowingcat_rust_kit as kit;
use serde::{Deserialize, Serialize};

use crate::license::LICENSE_SALT;

/// The settings file: the kit's shared fields plus [`Prefs`].
pub type Settings = kit::Settings<Prefs>;

/// The donation splash shows on every this-many starts (unlicensed users).
pub const NAG_EVERY: u64 = 10;

/// The choices for how often the page updates, in milliseconds.
pub const INTERVALS_MS: [u64; 3] = [1000, 2000, 5000];
/// The choices for how many processes the table shows.
pub const TOP_COUNTS: [usize; 3] = [5, 10, 17];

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
    fn an_empty_settings_file_gives_the_defaults() {
        let s = Settings::from_json("{}");
        assert_eq!(s.color_scheme, "Neon");
        assert_eq!(s.refresh_ms, 1000);
        assert_eq!(s.top_n, 17);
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
        assert_eq!(s.top_n, 17);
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
