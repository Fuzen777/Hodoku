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
/// Maximum manual concurrent extractions per drive setting (`0` = Auto SSD/HDD detection).
pub const MAX_DRIVE_CONCURRENCY: u8 = 4;
pub const DEFAULT_PASSWORD_PROMPT_TIMEOUT_SECS: u32 = 15;
pub const MAX_PASSWORD_PROMPT_TIMEOUT_SECS: u32 = 300;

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
    #[serde(alias = "off")]
    Solid,
    Mica,
    MicaAlt,
    #[serde(alias = "acrylicAlt")]
    Acrylic,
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

/// Supported right-click context-menu extraction actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ContextMenuAction {
    SmartKeep,
    SmartDelete,
    FolderKeep,
    FolderDelete,
    HereKeep,
    HereDelete,
}

impl ContextMenuAction {
    pub const ALL: [Self; 6] = [
        Self::SmartKeep,
        Self::FolderKeep,
        Self::HereKeep,
        Self::SmartDelete,
        Self::FolderDelete,
        Self::HereDelete,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::SmartKeep => "smart_keep",
            Self::FolderKeep => "folder_keep",
            Self::HereKeep => "here_keep",
            Self::SmartDelete => "smart_delete",
            Self::FolderDelete => "folder_delete",
            Self::HereDelete => "here_delete",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::SmartKeep => "Extract Smart",
            Self::FolderKeep => "Extract to Folder",
            Self::HereKeep => "Extract Here",
            Self::SmartDelete => "Extract Smart & Delete",
            Self::FolderDelete => "Extract to Folder & Delete",
            Self::HereDelete => "Extract Here & Delete",
        }
    }

    pub fn place_arg(self) -> &'static str {
        match self {
            Self::SmartKeep | Self::SmartDelete => "smart",
            Self::FolderKeep | Self::FolderDelete => "folder",
            Self::HereKeep | Self::HereDelete => "here",
        }
    }

    pub fn delete_after(self) -> bool {
        matches!(
            self,
            Self::SmartDelete | Self::FolderDelete | Self::HereDelete
        )
    }
}

/// One ordered entry in the context-menu configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextMenuEntry {
    pub action: ContextMenuAction,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// Explorer / file-manager right-click context-menu configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContextMenuSettings {
    /// `None` follows install mode: enabled for installed copies, disabled for portable copies.
    pub enabled: Option<bool>,
    /// `true` nests entries inside a `Hodoku` submenu; `false` places them directly in the menu.
    pub use_submenu: bool,
    pub entries: Vec<ContextMenuEntry>,
}

impl Default for ContextMenuSettings {
    fn default() -> Self {
        Self {
            enabled: None,
            use_submenu: true,
            entries: ContextMenuAction::ALL
                .into_iter()
                .map(|action| ContextMenuEntry {
                    action,
                    enabled: true,
                })
                .collect(),
        }
    }
}

impl ContextMenuSettings {
    pub fn is_enabled(&self, portable: bool) -> bool {
        self.enabled.unwrap_or(!portable)
    }

    pub fn normalized(mut self) -> Self {
        let mut seen = Vec::with_capacity(ContextMenuAction::ALL.len());
        let mut out = Vec::with_capacity(ContextMenuAction::ALL.len());
        for entry in self.entries {
            if !seen.contains(&entry.action) {
                seen.push(entry.action);
                out.push(entry);
            }
        }
        for action in ContextMenuAction::ALL {
            if !seen.contains(&action) {
                out.push(ContextMenuEntry {
                    action,
                    enabled: true,
                });
            }
        }
        self.entries = out;
        self
    }
}

/// Controls how Hodoku draws attention when a job needs a password or conflict decision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AttentionMode {
    NotifyOnly,
    ShowAndFlash,
    #[default]
    BringToFront,
}

/// Notification and foregrounding preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NotificationSettings {
    pub attention_mode: AttentionMode,
    pub error_notifications: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            attention_mode: AttentionMode::BringToFront,
            error_notifications: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateMode {
    Manual,
    #[default]
    Notify,
    Download,
    Auto,
}

/// Controls what happens when Hodoku is launched with archive path(s) (e.g. double-clicking an associated archive).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpenAction {
    #[default]
    Browse,
    Stage,
    Extract,
}

/// Per-user Windows Default Apps file-association registration settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileAssociationsSettings {
    /// `None` follows install mode: enabled for installed copies, disabled for portable copies.
    pub enabled: Option<bool>,
    /// Explicit chosen extensions (lowercase with leading dot). When `None`, resolves to
    /// `COMMON_EXTENSIONS` union any already-owned Hodoku extensions (or empty when disabled).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extensions: Option<Vec<String>>,
}

impl FileAssociationsSettings {
    pub fn is_enabled(&self, portable: bool) -> bool {
        match &self.extensions {
            Some(exts) => !exts.is_empty(),
            None => self.enabled.unwrap_or(!portable),
        }
    }

    pub fn normalized(mut self) -> Self {
        if let Some(exts) = self.extensions {
            let valid = crate::unpack::context_menu_extensions();
            let mut out = Vec::with_capacity(exts.len());
            for raw in exts {
                let trimmed = raw.trim().to_lowercase();
                if trimmed.is_empty() {
                    continue;
                }
                let with_dot = if trimmed.starts_with('.') {
                    trimmed
                } else {
                    format!(".{trimmed}")
                };
                if valid.contains(&with_dot.as_str()) {
                    out.push(with_dot);
                }
            }
            out.sort_unstable();
            out.dedup();
            self.enabled = Some(!out.is_empty());
            self.extensions = Some(out);
        }
        self
    }
}

/// Complete settings schema saved in `settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub default_place: UnpackPlace,
    pub default_delete: bool,
    pub open_action: OpenAction,
    pub show_window_after_secs: f64,
    pub password_prompt_timeout_secs: u32,
    /// `0` = Auto (SSD vs HDD detection); `1..=4` = explicit per-drive worker cap.
    pub drive_concurrency: u8,
    pub context_menu: ContextMenuSettings,
    pub file_associations: FileAssociationsSettings,
    pub notifications: NotificationSettings,
    pub appearance: AppearanceSettings,
    pub whats_new: WhatsNewSettings,
    pub update_mode: UpdateMode,
    pub last_run_version: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_place: UnpackPlace::Smart,
            default_delete: false,
            open_action: OpenAction::default(),
            show_window_after_secs: DEFAULT_SHOW_WINDOW_AFTER_SECS,
            password_prompt_timeout_secs: DEFAULT_PASSWORD_PROMPT_TIMEOUT_SECS,
            drive_concurrency: 0,
            context_menu: ContextMenuSettings::default(),
            file_associations: FileAssociationsSettings::default(),
            notifications: NotificationSettings::default(),
            appearance: AppearanceSettings::default(),
            whats_new: WhatsNewSettings::default(),
            update_mode: UpdateMode::default(),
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
        self.password_prompt_timeout_secs = self
            .password_prompt_timeout_secs
            .min(MAX_PASSWORD_PROMPT_TIMEOUT_SECS);
        self.drive_concurrency = self.drive_concurrency.min(MAX_DRIVE_CONCURRENCY);
        self.context_menu = self.context_menu.normalized();
        self.file_associations = self.file_associations.normalized();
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
        assert_eq!(def.drive_concurrency, 0);
        assert!(def.whats_new.auto_open);

        let too_many_workers = Settings {
            drive_concurrency: 99,
            ..Default::default()
        }
        .checked();
        assert_eq!(too_many_workers.drive_concurrency, MAX_DRIVE_CONCURRENCY);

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

    #[test]
    fn context_menu_defaults_enabled_resolution_and_normalization() {
        let def = ContextMenuSettings::default();
        assert_eq!(def.enabled, None);
        assert!(def.is_enabled(false));
        assert!(!def.is_enabled(true));
        assert!(def.use_submenu);
        assert_eq!(def.entries.len(), 6);
        assert!(def.entries.iter().all(|e| e.enabled));

        let custom = ContextMenuSettings {
            enabled: Some(true),
            use_submenu: false,
            entries: vec![
                ContextMenuEntry {
                    action: ContextMenuAction::HereDelete,
                    enabled: false,
                },
                ContextMenuEntry {
                    action: ContextMenuAction::HereDelete,
                    enabled: true,
                },
            ],
        }
        .normalized();
        assert!(custom.is_enabled(true));
        assert_eq!(custom.entries.len(), 6);
        assert_eq!(custom.entries[0].action, ContextMenuAction::HereDelete);
        assert!(!custom.entries[0].enabled);
        assert!(custom.entries[1..].iter().all(|e| e.enabled));

        let all_off = ContextMenuSettings {
            enabled: Some(true),
            use_submenu: true,
            entries: ContextMenuAction::ALL
                .into_iter()
                .map(|action| ContextMenuEntry {
                    action,
                    enabled: false,
                })
                .collect(),
        }
        .normalized();
        assert!(all_off.entries.iter().all(|e| !e.enabled));
    }

    #[test]
    fn backdrop_aliases_map_legacy_values() {
        assert_eq!(WindowBackdrop::default(), WindowBackdrop::Solid);
        let from_off: WindowBackdrop = serde_json::from_str(r#""off""#).unwrap();
        assert_eq!(from_off, WindowBackdrop::Solid);
        let from_acrylic_alt: WindowBackdrop = serde_json::from_str(r#""acrylicAlt""#).unwrap();
        assert_eq!(from_acrylic_alt, WindowBackdrop::Acrylic);
        assert_eq!(
            serde_json::to_string(&WindowBackdrop::Solid).unwrap(),
            r#""solid""#
        );
    }

    #[test]
    fn notification_settings_default_and_round_trip() {
        let def = NotificationSettings::default();
        assert_eq!(def.attention_mode, AttentionMode::BringToFront);
        assert!(def.error_notifications);

        let json = serde_json::to_string(&NotificationSettings {
            attention_mode: AttentionMode::ShowAndFlash,
            error_notifications: false,
        })
        .unwrap();
        let parsed: NotificationSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.attention_mode, AttentionMode::ShowAndFlash);
        assert!(!parsed.error_notifications);
    }

    #[test]
    fn open_action_and_file_associations_default_and_round_trip() {
        let def = Settings::default();
        assert_eq!(def.open_action, OpenAction::Browse);
        assert_eq!(def.file_associations.enabled, None);
        assert!(def.file_associations.is_enabled(false));
        assert!(!def.file_associations.is_enabled(true));

        for (action, expected) in [
            (OpenAction::Browse, r#""browse""#),
            (OpenAction::Stage, r#""stage""#),
            (OpenAction::Extract, r#""extract""#),
        ] {
            assert_eq!(serde_json::to_string(&action).unwrap(), expected);
            assert_eq!(
                serde_json::from_str::<OpenAction>(expected).unwrap(),
                action
            );
        }

        let json = serde_json::to_string(&Settings {
            open_action: OpenAction::Extract,
            file_associations: FileAssociationsSettings {
                enabled: Some(true),
                extensions: None,
            },
            ..Default::default()
        })
        .unwrap();
        let parsed: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.open_action, OpenAction::Extract);
        assert_eq!(parsed.file_associations.enabled, Some(true));
        assert_eq!(parsed.file_associations.extensions, None);
        assert!(parsed.file_associations.is_enabled(true));

        let normalized = FileAssociationsSettings {
            enabled: None,
            extensions: Some(vec![
                " ZIP ".into(),
                ".zip".into(),
                ".7z".into(),
                ".bogus".into(),
                "".into(),
            ]),
        }
        .normalized();
        assert_eq!(normalized.enabled, Some(true));
        assert_eq!(
            normalized.extensions,
            Some(vec![".7z".to_owned(), ".zip".to_owned()])
        );
        assert!(normalized.is_enabled(true));

        let empty = FileAssociationsSettings {
            enabled: Some(true),
            extensions: Some(vec![]),
        }
        .normalized();
        assert_eq!(empty.enabled, Some(false));
        assert!(!empty.is_enabled(false));
        assert!(!empty.is_enabled(true));
    }
}
