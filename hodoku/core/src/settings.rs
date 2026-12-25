//! Persistent application settings stored in `<data_folder>/settings.json`.
//!
//! Missing fields default and unknown fields are ignored so future tasks (such as `HODO-004` and
//! `HODO-005` context-menu lists) remain forward- and backward-compatible.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::atomic_file::write_atomically;
use crate::unpack::UnpackPlace;

/// Default delay (seconds) before showing the extraction window on silent right-click jobs.
pub const DEFAULT_SHOW_WINDOW_AFTER_SECS: f64 = 3.0;
pub const MAX_SHOW_WINDOW_AFTER_SECS: f64 = 30.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowBackdrop {
    #[default]
    Off,
    Mica,
    MicaAlt,
    Acrylic,
    AcrylicAlt,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppearanceSettings {
    pub theme: Theme,
    pub backdrop: WindowBackdrop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WhatsNewSettings {
    pub auto_open: bool,
}

impl Default for WhatsNewSettings {
    fn default() -> Self {
        Self { auto_open: true }
    }
}

/// Complete settings schema saved in `settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub default_place: UnpackPlace,
    pub default_delete: bool,
    pub show_window_after_secs: f64,
    pub appearance: AppearanceSettings,
    pub whats_new: WhatsNewSettings,
    pub last_run_version: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_place: UnpackPlace::Smart,
            default_delete: false,
            show_window_after_secs: DEFAULT_SHOW_WINDOW_AFTER_SECS,
            appearance: AppearanceSettings::default(),
            whats_new: WhatsNewSettings::default(),
            last_run_version: None,
        }
    }
}

impl Settings {
    /// Clamps numeric fields to safe bounds so hand-edited or corrupt values cannot break behavior.
    pub fn checked(mut self) -> Self {
        if !self.show_window_after_secs.is_finite() {
            self.show_window_after_secs = DEFAULT_SHOW_WINDOW_AFTER_SECS;
        } else {
            self.show_window_after_secs = self
                .show_window_after_secs
                .clamp(0.0, MAX_SHOW_WINDOW_AFTER_SECS);
        }
        self
    }
}

/// Thread-safe store backed by `<data_folder>/settings.json` with atomic replacement.
pub struct SettingsStore {
    path: PathBuf,
    current: Mutex<Settings>,
}

impl SettingsStore {
    /// Loads existing settings from `path`, falling back to defaults if absent or unreadable.
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let loaded = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str::<Settings>(&text)
                .unwrap_or_default()
                .checked(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Settings::default(),
            Err(error) => return Err(error),
        };
        Ok(Self {
            path,
            current: Mutex::new(loaded),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self) -> Settings {
        self.current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn save(&self, next: Settings) -> io::Result<Settings> {
        let checked = next.checked();
        let bytes = serde_json::to_vec_pretty(&checked)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let mut guard = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        write_atomically(&self.path, &bytes)?;
        *guard = checked.clone();
        Ok(checked)
    }

    pub fn update(&self, mutate: impl FnOnce(&mut Settings)) -> io::Result<Settings> {
        let mut guard = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut next = guard.clone();
        mutate(&mut next);
        let checked = next.checked();
        let bytes = serde_json::to_vec_pretty(&checked)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        write_atomically(&self.path, &bytes)?;
        *guard = checked.clone();
        Ok(checked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_clamping_work() {
        let def = Settings::default();
        assert_eq!(def.default_place, UnpackPlace::Smart);
        assert!(!def.default_delete);
        assert_eq!(def.show_window_after_secs, 3.0);
        assert!(def.whats_new.auto_open);

        let high = Settings {
            show_window_after_secs: 99.0,
            ..Default::default()
        }
        .checked();
        assert_eq!(high.show_window_after_secs, MAX_SHOW_WINDOW_AFTER_SECS);

        let low = Settings {
            show_window_after_secs: -5.0,
            ..Default::default()
        }
        .checked();
        assert_eq!(low.show_window_after_secs, 0.0);

        let nan = Settings {
            show_window_after_secs: f64::NAN,
            ..Default::default()
        }
        .checked();
        assert_eq!(nan.show_window_after_secs, DEFAULT_SHOW_WINDOW_AFTER_SECS);
    }

    #[test]
    fn tolerates_unknown_fields_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{ "defaultPlace": "archiveFolder", "showWindowAfterSecs": 1.5, "futureContextMenu": [1, 2, 3] }"#,
        )
        .unwrap();

        let store = SettingsStore::open(path.clone()).unwrap();
        let loaded = store.get();
        assert_eq!(loaded.default_place, UnpackPlace::ArchiveFolder);
        assert_eq!(loaded.show_window_after_secs, 1.5);
        assert_eq!(loaded.appearance.theme, Theme::Auto);

        let updated = store
            .update(|s| {
                s.default_delete = true;
                s.appearance.theme = Theme::Dark;
                s.appearance.backdrop = WindowBackdrop::Mica;
            })
            .unwrap();
        assert!(updated.default_delete);

        let reloaded = SettingsStore::open(path).unwrap().get();
        assert_eq!(reloaded, updated);
    }
}
