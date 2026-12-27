//! Per-user Windows Default Apps file-association registration under `HKCU`.
//!
//! Registers a `Hodoku.Archive` ProgID, `Applications\Hodoku.exe` open handler,
//! `OpenWithProgids` entries, `Software\Hodoku\Capabilities`, and `RegisteredApplications\Hodoku`
//! strictly for the user's chosen subset of archive extensions (`context_menu_extensions()`).
//! Claims checked extensions directly via `HKCU\Software\Classes\<ext>` only when no Windows
//! `UserChoice` / `UserChoiceLatest` or non-Hodoku `HKCU` override exists, with ownership-safe
//! cleanup so another copy's registration and unrelated apps are always preserved.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::context_menu::{
    Registry, ShellAssociation, exe_in_command, icon_for, prune_if_empty, same_path,
};
use crate::settings::FileAssociationsSettings;
use crate::unpack::context_menu_extensions;

pub const PROG_ID: &str = "Hodoku.Archive";
const APP_EXEC_PROG_ID: &str = r"Applications\Hodoku.exe";
const PROG_ID_KEY: &str = r"Software\Classes\Hodoku.Archive";
const APP_EXEC_KEY: &str = r"Software\Classes\Applications\Hodoku.exe";
const APP_KEY: &str = r"Software\Hodoku";
const CAPABILITIES_KEY: &str = r"Software\Hodoku\Capabilities";
const CAPABILITIES_ASSOC_KEY: &str = r"Software\Hodoku\Capabilities\FileAssociations";
const REGISTERED_APPS_KEY: &str = r"Software\RegisteredApplications";
const REGISTERED_APP_NAME: &str = "Hodoku";
const OWNER_VALUE: &str = "FileAssociationsExe";
const KEY_OWNER_VALUE: &str = "HodokuExe";
const FILE_EXTS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts";

/// Everyday archive and first-volume split formats pre-selected by the **Common** preset.
pub const COMMON_EXTENSIONS: &[&str] = &[".zip", ".rar", ".7z", ".001", ".r00", ".z01"];

/// Unix and compressed tarball formats included in the **Extended** preset alongside **Common**.
pub const UNIX_COMPRESSED_EXTENSIONS: &[&str] = &[
    ".tar", ".gz", ".tgz", ".bz2", ".tbz2", ".xz", ".txz", ".zst", ".tzst",
];

/// Comic-archive and disk-image formats grouped separately from everyday archives.
pub const COMICS_AND_IMAGES_EXTENSIONS: &[&str] = &[".cbz", ".cbr", ".iso", ".cab"];

/// Category used to group archive extensions in the Settings format picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExtensionGroup {
    Common,
    UnixCompressed,
    ComicsAndImages,
    Rare,
}

/// Live Windows default-handler ownership state for a single archive extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExtensionOwnerKind {
    /// Confirmed in Windows `UserChoice` / `UserChoiceLatest`.
    Hodoku,
    /// Active via Hodoku's per-user `HKCU\Software\Classes\<ext>` direct claim (no `UserChoice`).
    HodokuDirect,
    /// Currently owned by another application or Windows built-in handler.
    Other,
    /// No `UserChoice`, `HKCU`, or `HKLM` default handler exists.
    Unclaimed,
}

/// Per-extension ownership and group metadata returned to the Settings picker.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionAssociationStatus {
    pub extension: String,
    pub group: ExtensionGroup,
    pub owner_kind: ExtensionOwnerKind,
    pub owner_label: Option<String>,
    pub can_direct_claim: bool,
}

/// Current ownership state of Hodoku's Windows Default Apps file-association registration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAssociationsStatus {
    pub registered: bool,
    pub owned_by_this_copy: bool,
    pub holder_path: Option<String>,
    pub effective_extensions: Vec<String>,
    pub extensions: Vec<ExtensionAssociationStatus>,
}

fn open_command_for(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

fn open_with_progids_key(ext: &str) -> String {
    format!(r"Software\Classes\{ext}\OpenWithProgids")
}

fn ext_key(ext: &str) -> String {
    format!(r"Software\Classes\{ext}")
}

fn owner_of_handler_key(registry: &dyn Registry, key: &str) -> Option<PathBuf> {
    if let Some(owner) = registry
        .get(key, KEY_OWNER_VALUE)
        .filter(|value| !value.is_empty())
    {
        return Some(PathBuf::from(owner));
    }
    registry
        .get(&format!(r"{key}\shell\open\command"), "")
        .and_then(|cmd| exe_in_command(&cmd))
}

fn is_hodoku_prog_id(prog_id: &str) -> bool {
    let trimmed = prog_id.trim();
    trimmed.eq_ignore_ascii_case(PROG_ID) || trimmed.eq_ignore_ascii_case(APP_EXEC_PROG_ID)
}

fn user_choice_prog_id(registry: &dyn Registry, ext: &str) -> Option<String> {
    registry
        .get(
            &format!(r"{FILE_EXTS_KEY}\{ext}\UserChoiceLatest\ProgId"),
            "ProgId",
        )
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            registry
                .get(&format!(r"{FILE_EXTS_KEY}\{ext}\UserChoice"), "ProgId")
                .filter(|value| !value.trim().is_empty())
        })
}

fn read_friendly_name(registry: &dyn Registry, key: &str, value_name: &str) -> Option<String> {
    registry
        .get(key, value_name)
        .or_else(|| registry.get_hklm(key, value_name))
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty() && !value.starts_with('@'))
}

fn is_windows_builtin_prog_id(prog_id: &str) -> bool {
    let lower = prog_id.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "compressedfolder" | "cabfolder" | "archivefolder" | "windows.isofile"
    ) || lower.starts_with("windows.")
        || lower.starts_with("explorer.")
}

fn prog_id_exists(registry: &dyn Registry, prog_id: &str) -> bool {
    let trimmed = prog_id.trim();
    if trimmed.is_empty() {
        return false;
    }
    let class_key = format!(r"Software\Classes\{trimmed}");
    registry.key_exists(&class_key) || registry.key_exists_hklm(&class_key)
}

fn friendly_owner_name(registry: &dyn Registry, prog_id: &str) -> String {
    let trimmed = prog_id.trim();
    if is_hodoku_prog_id(trimmed) {
        return "Hodoku".to_owned();
    }

    if is_windows_builtin_prog_id(trimmed) {
        return "Windows".to_owned();
    }

    let class_key = format!(r"Software\Classes\{trimmed}");
    if let Some(name) = read_friendly_name(
        registry,
        &format!(r"{class_key}\Application"),
        "ApplicationName",
    ) {
        return name;
    }
    if let Some(name) = read_friendly_name(registry, &class_key, "FriendlyAppName") {
        return name;
    }

    if let Some(rest) = trimmed
        .get(..r"Applications\".len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(r"Applications\"))
        .and_then(|_| trimmed.get(r"Applications\".len()..))
    {
        let stripped = rest
            .get(rest.len().saturating_sub(4)..)
            .filter(|suffix| suffix.eq_ignore_ascii_case(".exe"))
            .map_or(rest, |_| &rest[..rest.len() - 4]);
        if !stripped.is_empty() {
            return stripped.to_owned();
        }
    }

    if let Some((prefix, _)) = trimmed.split_once('.')
        && !prefix.is_empty()
    {
        return prefix.to_owned();
    }

    trimmed.to_owned()
}

fn can_direct_claim(registry: &dyn Registry, ext: &str) -> bool {
    let has_live_user_choice = user_choice_prog_id(registry, ext)
        .is_some_and(|prog_id| prog_id_exists(registry, &prog_id));
    if has_live_user_choice {
        return false;
    }
    registry
        .get(&ext_key(ext), "")
        .filter(|value| !value.trim().is_empty())
        .is_none_or(|value| {
            let trimmed = value.trim();
            trimmed.eq_ignore_ascii_case(PROG_ID) || !prog_id_exists(registry, trimmed)
        })
}

fn inspect_extension(
    registry: &dyn Registry,
    ext: &str,
    group: ExtensionGroup,
) -> ExtensionAssociationStatus {
    let can_claim = can_direct_claim(registry, ext);

    match registry.resolve_association(ext) {
        ShellAssociation::Handler {
            prog_id,
            friendly_app_name,
        } => {
            let is_hodoku = prog_id.as_deref().is_some_and(is_hodoku_prog_id)
                || friendly_app_name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case("Hodoku"));
            if is_hodoku {
                let is_user_choice = user_choice_prog_id(registry, ext)
                    .as_deref()
                    .is_some_and(is_hodoku_prog_id);
                return ExtensionAssociationStatus {
                    extension: ext.to_owned(),
                    group,
                    owner_kind: if is_user_choice {
                        ExtensionOwnerKind::Hodoku
                    } else {
                        ExtensionOwnerKind::HodokuDirect
                    },
                    owner_label: Some("Hodoku".to_owned()),
                    can_direct_claim: !is_user_choice,
                };
            }

            let is_windows = prog_id.as_deref().is_some_and(is_windows_builtin_prog_id)
                || friendly_app_name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case("Windows Explorer"));
            let label = if is_windows {
                "Windows".to_owned()
            } else {
                friendly_app_name
                    .map(|name| name.trim().to_owned())
                    .filter(|name| !name.is_empty() && !name.starts_with('@'))
                    .or_else(|| {
                        prog_id
                            .as_deref()
                            .map(|id| friendly_owner_name(registry, id))
                    })
                    .unwrap_or_else(|| "Other App".to_owned())
            };

            return ExtensionAssociationStatus {
                extension: ext.to_owned(),
                group,
                owner_kind: ExtensionOwnerKind::Other,
                owner_label: Some(label),
                can_direct_claim: can_claim,
            };
        }
        ShellAssociation::None => {
            return ExtensionAssociationStatus {
                extension: ext.to_owned(),
                group,
                owner_kind: ExtensionOwnerKind::Unclaimed,
                owner_label: None,
                can_direct_claim: can_claim,
            };
        }
        ShellAssociation::FallbackToRegistry => {}
    }

    if let Some(prog_id) = user_choice_prog_id(registry, ext)
        && prog_id_exists(registry, &prog_id)
    {
        return if is_hodoku_prog_id(&prog_id) {
            ExtensionAssociationStatus {
                extension: ext.to_owned(),
                group,
                owner_kind: ExtensionOwnerKind::Hodoku,
                owner_label: Some("Hodoku".to_owned()),
                can_direct_claim: false,
            }
        } else {
            ExtensionAssociationStatus {
                extension: ext.to_owned(),
                group,
                owner_kind: ExtensionOwnerKind::Other,
                owner_label: Some(friendly_owner_name(registry, &prog_id)),
                can_direct_claim: false,
            }
        };
    }

    if let Some(prog_id) = registry
        .get(&ext_key(ext), "")
        .filter(|value| !value.trim().is_empty())
        && prog_id_exists(registry, &prog_id)
    {
        return if is_hodoku_prog_id(&prog_id) {
            ExtensionAssociationStatus {
                extension: ext.to_owned(),
                group,
                owner_kind: ExtensionOwnerKind::HodokuDirect,
                owner_label: Some("Hodoku".to_owned()),
                can_direct_claim: true,
            }
        } else {
            ExtensionAssociationStatus {
                extension: ext.to_owned(),
                group,
                owner_kind: ExtensionOwnerKind::Other,
                owner_label: Some(friendly_owner_name(registry, &prog_id)),
                can_direct_claim: false,
            }
        };
    }

    if let Some(prog_id) = registry
        .get_hklm(&ext_key(ext), "")
        .filter(|value| !value.trim().is_empty())
        && prog_id_exists(registry, &prog_id)
    {
        return if is_hodoku_prog_id(&prog_id) {
            ExtensionAssociationStatus {
                extension: ext.to_owned(),
                group,
                owner_kind: ExtensionOwnerKind::HodokuDirect,
                owner_label: Some("Hodoku".to_owned()),
                can_direct_claim: true,
            }
        } else {
            ExtensionAssociationStatus {
                extension: ext.to_owned(),
                group,
                owner_kind: ExtensionOwnerKind::Other,
                owner_label: Some(friendly_owner_name(registry, &prog_id)),
                can_direct_claim: true,
            }
        };
    }

    ExtensionAssociationStatus {
        extension: ext.to_owned(),
        group,
        owner_kind: ExtensionOwnerKind::Unclaimed,
        owner_label: None,
        can_direct_claim: can_claim,
    }
}

/// Returns all 31 supported single-dot extensions partitioned into Common, Unix & Compressed,
/// Comics & Disk Images, and Rare & Legacy groups without duplicates.
pub fn grouped_extensions() -> Vec<(&'static str, ExtensionGroup)> {
    let all = context_menu_extensions();
    let mut out = Vec::with_capacity(all.len());
    for &ext in COMMON_EXTENSIONS {
        if all.contains(&ext) {
            out.push((ext, ExtensionGroup::Common));
        }
    }
    for &ext in UNIX_COMPRESSED_EXTENSIONS {
        if all.contains(&ext) && !COMMON_EXTENSIONS.contains(&ext) {
            out.push((ext, ExtensionGroup::UnixCompressed));
        }
    }
    for &ext in COMICS_AND_IMAGES_EXTENSIONS {
        if all.contains(&ext)
            && !COMMON_EXTENSIONS.contains(&ext)
            && !UNIX_COMPRESSED_EXTENSIONS.contains(&ext)
        {
            out.push((ext, ExtensionGroup::ComicsAndImages));
        }
    }
    for ext in all {
        if !COMMON_EXTENSIONS.contains(&ext)
            && !UNIX_COMPRESSED_EXTENSIONS.contains(&ext)
            && !COMICS_AND_IMAGES_EXTENSIONS.contains(&ext)
        {
            out.push((ext, ExtensionGroup::Rare));
        }
    }
    out
}

/// Resolves the effective list of registered extensions for `settings`.
///
/// Legacy configs with `extensions: None` keep portable copies off by default and, when enabled,
/// start with [`COMMON_EXTENSIONS`] plus any supported extension already owned by Hodoku.
pub fn resolve_extensions(
    registry: &dyn Registry,
    settings: &FileAssociationsSettings,
    portable: bool,
) -> Vec<String> {
    let normalized = settings.clone().normalized();
    if let Some(exts) = normalized.extensions {
        return exts;
    }
    if !normalized.is_enabled(portable) {
        return Vec::new();
    }

    let mut chosen: BTreeSet<String> = COMMON_EXTENSIONS
        .iter()
        .map(|ext| (*ext).to_owned())
        .collect();
    for ext in context_menu_extensions() {
        let inspected = inspect_extension(registry, ext, ExtensionGroup::Rare);
        if matches!(
            inspected.owner_kind,
            ExtensionOwnerKind::Hodoku | ExtensionOwnerKind::HodokuDirect
        ) {
            chosen.insert(ext.to_owned());
        }
    }
    chosen.into_iter().collect()
}

/// Returns whether Hodoku currently has Default Apps registration entries in `HKCU`.
pub fn is_registered(registry: &dyn Registry) -> bool {
    registry.key_exists(PROG_ID_KEY)
        || registry
            .get(REGISTERED_APPS_KEY, REGISTERED_APP_NAME)
            .is_some()
}

fn remove_direct_claim_if_hodoku(registry: &dyn Registry, ext: &str) -> io::Result<()> {
    let key = ext_key(ext);
    if registry
        .get(&key, "")
        .is_some_and(|value| value.trim().eq_ignore_ascii_case(PROG_ID))
    {
        registry.remove_value(&key, "")?;
    }
    Ok(())
}

/// Applies `settings` to the current user's HKCU Default Apps registry keys for `exe`.
///
/// When no extensions are selected (or legacy disabled), delegates to [`unregister`], removing
/// only keys owned by `exe`.
pub fn apply(
    registry: &dyn Registry,
    exe: &Path,
    settings: &FileAssociationsSettings,
    portable: bool,
) -> io::Result<()> {
    let selected = resolve_extensions(registry, settings, portable);
    if selected.is_empty() {
        return unregister(registry, exe);
    }
    let selected_set: BTreeSet<&str> = selected.iter().map(String::as_str).collect();

    let exe_str = exe.display().to_string();
    let icon = icon_for(exe);
    let open_command = open_command_for(exe);

    registry.set(PROG_ID_KEY, "", "Hodoku Archive")?;
    registry.set(PROG_ID_KEY, KEY_OWNER_VALUE, &exe_str)?;
    registry.set(&format!(r"{PROG_ID_KEY}\DefaultIcon"), "", &icon)?;
    registry.set(
        &format!(r"{PROG_ID_KEY}\shell\open\command"),
        "",
        &open_command,
    )?;

    registry.set(APP_EXEC_KEY, "FriendlyAppName", "Hodoku")?;
    registry.set(APP_EXEC_KEY, KEY_OWNER_VALUE, &exe_str)?;
    registry.set(&format!(r"{APP_EXEC_KEY}\DefaultIcon"), "", &icon)?;
    registry.set(
        &format!(r"{APP_EXEC_KEY}\shell\open\command"),
        "",
        &open_command,
    )?;

    let supported_types_key = format!(r"{APP_EXEC_KEY}\SupportedTypes");
    for ext in context_menu_extensions() {
        let owp_key = open_with_progids_key(ext);
        let class_key = ext_key(ext);
        if selected_set.contains(ext) {
            registry.set(&supported_types_key, ext, "")?;
            registry.set(&owp_key, PROG_ID, "")?;
            registry.set(CAPABILITIES_ASSOC_KEY, ext, PROG_ID)?;
            if can_direct_claim(registry, ext) {
                registry.set(&class_key, "", PROG_ID)?;
            }
        } else {
            registry.remove_value(CAPABILITIES_ASSOC_KEY, ext)?;
            registry.remove_value(&supported_types_key, ext)?;
            registry.remove_value(&owp_key, PROG_ID)?;
            prune_if_empty(registry, &owp_key)?;
            remove_direct_claim_if_hodoku(registry, ext)?;
            prune_if_empty(registry, &class_key)?;
        }
    }

    registry.set(CAPABILITIES_KEY, "ApplicationName", "Hodoku")?;
    registry.set(
        CAPABILITIES_KEY,
        "ApplicationDescription",
        "Fast archive extractor and browser for Windows.",
    )?;
    registry.set(CAPABILITIES_KEY, KEY_OWNER_VALUE, &exe_str)?;

    registry.set(REGISTERED_APPS_KEY, REGISTERED_APP_NAME, CAPABILITIES_KEY)?;
    registry.set(APP_KEY, OWNER_VALUE, &exe_str)?;

    registry.changed();
    Ok(())
}

/// Removes only Hodoku file-association keys owned by `exe`, leaving any other copy's keys,
/// unrelated `OpenWithProgids` values, non-Hodoku direct defaults, and context-menu ownership
/// untouched.
pub fn unregister(registry: &dyn Registry, exe: &Path) -> io::Result<()> {
    let prog_id_owner = owner_of_handler_key(registry, PROG_ID_KEY);
    let app_exec_owner = owner_of_handler_key(registry, APP_EXEC_KEY);
    let capabilities_owner = registry
        .get(CAPABILITIES_KEY, KEY_OWNER_VALUE)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            registry
                .get(APP_KEY, OWNER_VALUE)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| prog_id_owner.clone());

    if prog_id_owner
        .as_deref()
        .is_some_and(|holder| same_path(holder, exe))
    {
        registry.remove_key(PROG_ID_KEY)?;
        for ext in context_menu_extensions() {
            let owp_key = open_with_progids_key(ext);
            remove_direct_claim_if_hodoku(registry, ext)?;
            registry.remove_value(&owp_key, PROG_ID)?;
            prune_if_empty(registry, &owp_key)?;
            prune_if_empty(registry, &ext_key(ext))?;
        }
    }

    if app_exec_owner
        .as_deref()
        .is_some_and(|holder| same_path(holder, exe))
    {
        registry.remove_key(APP_EXEC_KEY)?;
    }

    if capabilities_owner
        .as_deref()
        .is_some_and(|holder| same_path(holder, exe))
    {
        registry.remove_key(CAPABILITIES_KEY)?;
        if let Some(target) = registry.get(REGISTERED_APPS_KEY, REGISTERED_APP_NAME)
            && target.eq_ignore_ascii_case(CAPABILITIES_KEY)
        {
            registry.remove_value(REGISTERED_APPS_KEY, REGISTERED_APP_NAME)?;
        }
    }

    if let Some(holder) = registry.get(APP_KEY, OWNER_VALUE)
        && same_path(Path::new(&holder), exe)
    {
        registry.remove_value(APP_KEY, OWNER_VALUE)?;
    }
    prune_if_empty(registry, APP_KEY)?;

    registry.changed();
    Ok(())
}

/// Inspects current HKCU file-association registration state and live per-extension ownership
/// relative to `exe` and `settings`.
pub fn status(
    registry: &dyn Registry,
    exe: &Path,
    settings: &FileAssociationsSettings,
    portable: bool,
) -> FileAssociationsStatus {
    let registered = is_registered(registry);

    let holder_path = if registered {
        owner_of_handler_key(registry, PROG_ID_KEY)
            .or_else(|| {
                registry
                    .get(CAPABILITIES_KEY, KEY_OWNER_VALUE)
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| {
                registry
                    .get(APP_KEY, OWNER_VALUE)
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            })
            .map(|path| path.display().to_string())
    } else {
        None
    };

    let owned_by_this_copy = registered
        && holder_path
            .as_deref()
            .is_some_and(|holder| same_path(Path::new(holder), exe));

    let effective_extensions = resolve_extensions(registry, settings, portable);
    let extensions = grouped_extensions()
        .into_iter()
        .map(|(ext, group)| inspect_extension(registry, ext, group))
        .collect();

    FileAssociationsStatus {
        registered,
        owned_by_this_copy,
        holder_path,
        effective_extensions,
        extensions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context_menu::FakeRegistry;

    #[test]
    fn grouped_extensions_partitions_all_supported_extensions() {
        let grouped = grouped_extensions();
        let all = context_menu_extensions();
        assert_eq!(grouped.len(), all.len());

        let common_count = grouped
            .iter()
            .filter(|(_, group)| *group == ExtensionGroup::Common)
            .count();
        let unix_count = grouped
            .iter()
            .filter(|(_, group)| *group == ExtensionGroup::UnixCompressed)
            .count();
        let comics_count = grouped
            .iter()
            .filter(|(_, group)| *group == ExtensionGroup::ComicsAndImages)
            .count();
        let rare_count = grouped
            .iter()
            .filter(|(_, group)| *group == ExtensionGroup::Rare)
            .count();

        assert_eq!(common_count, 6);
        assert_eq!(unix_count, 9);
        assert_eq!(comics_count, 4);
        assert_eq!(rare_count, 12);

        let mut seen = BTreeSet::new();
        for (ext, _) in grouped {
            assert!(all.contains(&ext), "unexpected extension {ext}");
            assert!(seen.insert(ext), "duplicate extension {ext}");
        }
    }

    #[test]
    fn registers_progid_applications_open_with_and_capabilities_for_common_by_default() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");
        let settings = FileAssociationsSettings::default();

        apply(&reg, exe, &settings, false).unwrap();

        assert_eq!(reg.get(PROG_ID_KEY, "").as_deref(), Some("Hodoku Archive"));
        assert_eq!(
            reg.get(PROG_ID_KEY, KEY_OWNER_VALUE).as_deref(),
            Some(r"C:\Apps\Hodoku\Hodoku.exe")
        );
        assert_eq!(
            reg.get(&format!(r"{PROG_ID_KEY}\DefaultIcon"), "")
                .as_deref(),
            Some(r#""C:\Apps\Hodoku\Hodoku.exe",0"#)
        );
        assert_eq!(
            reg.get(&format!(r"{PROG_ID_KEY}\shell\open\command"), "")
                .as_deref(),
            Some(r#""C:\Apps\Hodoku\Hodoku.exe" "%1""#)
        );

        assert_eq!(
            reg.get(APP_EXEC_KEY, "FriendlyAppName").as_deref(),
            Some("Hodoku")
        );
        assert_eq!(
            reg.get(&format!(r"{APP_EXEC_KEY}\shell\open\command"), "")
                .as_deref(),
            Some(r#""C:\Apps\Hodoku\Hodoku.exe" "%1""#)
        );

        for ext in COMMON_EXTENSIONS {
            assert_eq!(
                reg.get(&format!(r"{APP_EXEC_KEY}\SupportedTypes"), ext)
                    .as_deref(),
                Some("")
            );
            assert_eq!(
                reg.get(&open_with_progids_key(ext), PROG_ID).as_deref(),
                Some("")
            );
            assert_eq!(
                reg.get(CAPABILITIES_ASSOC_KEY, ext).as_deref(),
                Some(PROG_ID)
            );
            assert_eq!(reg.get(&ext_key(ext), "").as_deref(), Some(PROG_ID));
        }

        // Unselected Unix, comic, and rare formats are not registered.
        for ext in [
            ".tar", ".gz", ".bz2", ".cbz", ".cbr", ".iso", ".arj", ".deb",
        ] {
            assert_eq!(reg.get(CAPABILITIES_ASSOC_KEY, ext), None);
            assert_eq!(
                reg.get(&format!(r"{APP_EXEC_KEY}\SupportedTypes"), ext),
                None
            );
            assert_eq!(reg.get(&open_with_progids_key(ext), PROG_ID), None);
            assert_eq!(reg.get(&ext_key(ext), ""), None);
        }

        let st = status(&reg, exe, &settings, false);
        assert!(st.registered);
        assert!(st.owned_by_this_copy);
        assert_eq!(
            st.holder_path.as_deref(),
            Some(r"C:\Apps\Hodoku\Hodoku.exe")
        );
        assert_eq!(st.effective_extensions.len(), COMMON_EXTENSIONS.len());
        assert_eq!(st.extensions.len(), 31);
    }

    #[test]
    fn direct_claim_respects_user_choice_and_hkcu_overrides_but_claims_unclaimed_and_hklm() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");

        // Register live ProgID classes so they are recognized as installed apps.
        reg.set(r"Software\Classes\Bandizip.zip", "", "Bandizip ZIP")
            .unwrap();
        reg.set(r"Software\Classes\Bandizip.rar", "", "Bandizip RAR")
            .unwrap();
        reg.set(r"Software\Classes\PeaZip.TZST", "", "PeaZip TZST")
            .unwrap();
        reg.set_hklm(r"Software\Classes\Windows.IsoFile", "", "Disc Image File");
        reg.set_hklm(r"Software\Classes\CABFolder", "", "Cabinet File");

        // UserChoiceLatest on .zip (Bandizip)
        reg.set(
            &format!(r"{FILE_EXTS_KEY}\.zip\UserChoiceLatest\ProgId"),
            "ProgId",
            "Bandizip.zip",
        )
        .unwrap();
        // Legacy UserChoice on .rar (Bandizip)
        reg.set(
            &format!(r"{FILE_EXTS_KEY}\.rar\UserChoice"),
            "ProgId",
            "Bandizip.rar",
        )
        .unwrap();
        // Non-Hodoku HKCU override on .tzst (PeaZip)
        reg.set(&ext_key(".tzst"), "", "PeaZip.TZST").unwrap();
        // HKLM-only default on .iso (Windows built-in)
        reg.set_hklm(&ext_key(".iso"), "", "Windows.IsoFile");

        let settings = FileAssociationsSettings {
            enabled: Some(true),
            extensions: Some(vec![
                ".zip".into(),
                ".rar".into(),
                ".tzst".into(),
                ".iso".into(),
                ".r00".into(),
            ]),
        };

        apply(&reg, exe, &settings, false).unwrap();

        // Protected or non-Hodoku HKCU entries must remain untouched.
        assert_eq!(reg.get(&ext_key(".zip"), ""), None);
        assert_eq!(reg.get(&ext_key(".rar"), ""), None);
        assert_eq!(
            reg.get(&ext_key(".tzst"), "").as_deref(),
            Some("PeaZip.TZST")
        );
        // HKLM-only (.iso) and unclaimed (.r00) are claimed directly in HKCU.
        assert_eq!(reg.get(&ext_key(".iso"), "").as_deref(), Some(PROG_ID));
        assert_eq!(reg.get(&ext_key(".r00"), "").as_deref(), Some(PROG_ID));

        let st = status(&reg, exe, &settings, false);
        let find = |ext: &str| {
            st.extensions
                .iter()
                .find(|item| item.extension == ext)
                .unwrap()
        };

        assert_eq!(find(".zip").owner_kind, ExtensionOwnerKind::Other);
        assert_eq!(find(".zip").owner_label.as_deref(), Some("Bandizip"));
        assert!(!find(".zip").can_direct_claim);

        assert_eq!(find(".rar").owner_kind, ExtensionOwnerKind::Other);
        assert_eq!(find(".rar").owner_label.as_deref(), Some("Bandizip"));
        assert!(!find(".rar").can_direct_claim);

        assert_eq!(find(".tzst").owner_kind, ExtensionOwnerKind::Other);
        assert_eq!(find(".tzst").owner_label.as_deref(), Some("PeaZip"));
        assert!(!find(".tzst").can_direct_claim);

        assert_eq!(find(".iso").owner_kind, ExtensionOwnerKind::HodokuDirect);
        assert_eq!(find(".iso").owner_label.as_deref(), Some("Hodoku"));
        assert!(find(".iso").can_direct_claim);

        assert_eq!(find(".r00").owner_kind, ExtensionOwnerKind::HodokuDirect);
        assert_eq!(find(".r00").owner_label.as_deref(), Some("Hodoku"));
        assert!(find(".r00").can_direct_claim);

        // Unselected HKLM-only entry reports owner with can_direct_claim: true.
        reg.set_hklm(&ext_key(".cab"), "", "CABFolder");
        let st_after = status(&reg, exe, &settings, false);
        let cab = st_after
            .extensions
            .iter()
            .find(|item| item.extension == ".cab")
            .unwrap();
        assert_eq!(cab.owner_kind, ExtensionOwnerKind::Other);
        assert_eq!(cab.owner_label.as_deref(), Some("Windows"));
        assert!(cab.can_direct_claim);
    }

    #[test]
    fn shrinking_selection_removes_unchecked_keys_and_hodoku_direct_claims() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");

        // Pre-existing unrelated OpenWithProgids and live HKCU default on .tzst.
        reg.set(&open_with_progids_key(".7z"), "Other.Archive", "")
            .unwrap();
        reg.set(r"Software\Classes\PeaZip.TZST", "", "PeaZip TZST")
            .unwrap();
        reg.set(&ext_key(".tzst"), "", "PeaZip.TZST").unwrap();

        let all = FileAssociationsSettings {
            enabled: Some(true),
            extensions: Some(
                context_menu_extensions()
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
            ),
        };
        apply(&reg, exe, &all, false).unwrap();
        assert_eq!(reg.get(&ext_key(".arj"), "").as_deref(), Some(PROG_ID));
        assert_eq!(
            reg.get(CAPABILITIES_ASSOC_KEY, ".arj").as_deref(),
            Some(PROG_ID)
        );

        let common = FileAssociationsSettings {
            enabled: Some(true),
            extensions: Some(vec![".zip".into(), ".tzst".into()]),
        };
        apply(&reg, exe, &common, false).unwrap();

        assert_eq!(
            reg.get(CAPABILITIES_ASSOC_KEY, ".zip").as_deref(),
            Some(PROG_ID)
        );
        assert_eq!(reg.get(CAPABILITIES_ASSOC_KEY, ".arj"), None);
        assert_eq!(
            reg.get(&format!(r"{APP_EXEC_KEY}\SupportedTypes"), ".arj"),
            None
        );
        assert_eq!(reg.get(&open_with_progids_key(".arj"), PROG_ID), None);
        assert_eq!(reg.get(&ext_key(".arj"), ""), None);

        // Unrelated OpenWithProgids and non-Hodoku direct claim remain intact.
        assert_eq!(
            reg.get(&open_with_progids_key(".7z"), "Other.Archive")
                .as_deref(),
            Some("")
        );
        assert_eq!(reg.get(&open_with_progids_key(".7z"), PROG_ID), None);
        assert_eq!(
            reg.get(&ext_key(".tzst"), "").as_deref(),
            Some("PeaZip.TZST")
        );
    }

    #[test]
    fn user_choice_latest_takes_precedence_and_recognizes_applications_hodoku_exe() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");

        reg.set(PROG_ID_KEY, "", "Hodoku Archive").unwrap();
        reg.set(APP_EXEC_KEY, "FriendlyAppName", "Hodoku").unwrap();
        reg.set(
            &format!(r"{FILE_EXTS_KEY}\.zip\UserChoice"),
            "ProgId",
            "Bandizip.zip",
        )
        .unwrap();
        reg.set(
            &format!(r"{FILE_EXTS_KEY}\.zip\UserChoiceLatest\ProgId"),
            "ProgId",
            r"Applications\Hodoku.exe",
        )
        .unwrap();
        reg.set(
            &format!(r"{FILE_EXTS_KEY}\.7z\UserChoiceLatest\ProgId"),
            "ProgId",
            PROG_ID,
        )
        .unwrap();

        let st = status(&reg, exe, &FileAssociationsSettings::default(), false);
        let zip = st
            .extensions
            .iter()
            .find(|i| i.extension == ".zip")
            .unwrap();
        let sevenz = st.extensions.iter().find(|i| i.extension == ".7z").unwrap();

        assert_eq!(zip.owner_kind, ExtensionOwnerKind::Hodoku);
        assert_eq!(zip.owner_label.as_deref(), Some("Hodoku"));
        assert_eq!(sevenz.owner_kind, ExtensionOwnerKind::Hodoku);
        assert_eq!(sevenz.owner_label.as_deref(), Some("Hodoku"));
    }

    #[test]
    fn defaults_on_for_installed_off_for_portable_and_migrates_existing_hodoku_owners() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"D:\Portable\Hodoku\Hodoku.exe");
        let defaults = FileAssociationsSettings::default();

        // Portable default is off -> does not register.
        apply(&reg, exe, &defaults, true).unwrap();
        assert!(!status(&reg, exe, &defaults, true).registered);

        // Legacy enabled: None on installed copy keeps non-Common .cbz already owned by Hodoku.
        reg.set(PROG_ID_KEY, "", "Hodoku Archive").unwrap();
        reg.set(
            &format!(r"{FILE_EXTS_KEY}\.cbz\UserChoice"),
            "ProgId",
            PROG_ID,
        )
        .unwrap();
        let resolved = resolve_extensions(&reg, &defaults, false);
        assert!(resolved.contains(&".zip".to_owned()));
        assert!(resolved.contains(&".cbz".to_owned()));
        assert!(!resolved.contains(&".arj".to_owned()));

        // Selecting explicit extension opts portable copy in; empty list opts it back out.
        let portable_on = FileAssociationsSettings {
            enabled: Some(true),
            extensions: Some(vec![".zip".into()]),
        };
        apply(&reg, exe, &portable_on, true).unwrap();
        assert!(status(&reg, exe, &portable_on, true).owned_by_this_copy);

        let portable_off = FileAssociationsSettings {
            enabled: Some(false),
            extensions: Some(vec![]),
        };
        apply(&reg, exe, &portable_off, true).unwrap();
        assert!(!status(&reg, exe, &portable_off, true).registered);
    }

    #[test]
    fn unregister_cleans_hodoku_direct_claims_and_respects_ownership() {
        let reg = FakeRegistry::default();
        let installed = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");
        let portable = Path::new(r"D:\Portable\Hodoku\Hodoku.exe");

        // Unrelated app OpenWithProgids value, live non-Hodoku direct claim, and context-menu marker.
        reg.set(&open_with_progids_key(".zip"), "OtherApp.Archive", "")
            .unwrap();
        reg.set(r"Software\Classes\PeaZip.TZST", "", "PeaZip TZST")
            .unwrap();
        reg.set(&ext_key(".tzst"), "", "PeaZip.TZST").unwrap();
        reg.set(APP_KEY, "ContextMenuExe", r"C:\Apps\Hodoku\Hodoku.exe")
            .unwrap();

        let settings = FileAssociationsSettings::default();
        apply(&reg, installed, &settings, false).unwrap();
        assert_eq!(reg.get(&ext_key(".zip"), "").as_deref(), Some(PROG_ID));

        // Portable copy cannot unregister installed copy's keys.
        unregister(&reg, portable).unwrap();
        let st_portable = status(&reg, portable, &settings, true);
        assert!(st_portable.registered);
        assert!(!st_portable.owned_by_this_copy);
        assert_eq!(reg.get(&ext_key(".zip"), "").as_deref(), Some(PROG_ID));

        // Installed copy unregisters cleanly while preserving OtherApp, PeaZip, and ContextMenuExe.
        unregister(&reg, installed).unwrap();
        assert!(!status(&reg, installed, &settings, false).registered);
        assert!(!reg.key_exists(PROG_ID_KEY));
        assert!(!reg.key_exists(APP_EXEC_KEY));
        assert!(!reg.key_exists(CAPABILITIES_KEY));
        assert_eq!(reg.get(REGISTERED_APPS_KEY, REGISTERED_APP_NAME), None);
        assert_eq!(reg.get(&ext_key(".zip"), ""), None);
        assert_eq!(
            reg.get(&ext_key(".tzst"), "").as_deref(),
            Some("PeaZip.TZST")
        );
        assert_eq!(
            reg.get(&open_with_progids_key(".zip"), "OtherApp.Archive")
                .as_deref(),
            Some("")
        );
        assert_eq!(reg.get(&open_with_progids_key(".zip"), PROG_ID), None);
        assert_eq!(
            reg.get(APP_KEY, "ContextMenuExe").as_deref(),
            Some(r"C:\Apps\Hodoku\Hodoku.exe")
        );
        assert_eq!(reg.get(APP_KEY, OWNER_VALUE), None);
    }

    #[test]
    fn orphaned_uninstalled_progids_do_not_report_phantom_owners_or_block_direct_claim() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");

        // Uninstalled Bandizip/PeaZip left dead ProgID strings (no Software\Classes\<ProgID>).
        reg.set(
            &format!(r"{FILE_EXTS_KEY}\.gz\UserChoice"),
            "ProgId",
            "Bandizip.gz",
        )
        .unwrap();
        reg.set(&ext_key(".gz"), "", "PeaZip.GZ").unwrap();

        reg.set(
            &format!(r"{FILE_EXTS_KEY}\.001\UserChoice"),
            "ProgId",
            "Bandizip.001",
        )
        .unwrap();
        reg.set_shell_association(
            ".001",
            ShellAssociation::Handler {
                prog_id: Some(PROG_ID.to_owned()),
                friendly_app_name: Some("Hodoku".to_owned()),
            },
        );
        reg.set_shell_association(".tgz", ShellAssociation::None);
        reg.set_shell_association(
            ".iso",
            ShellAssociation::Handler {
                prog_id: Some("Windows.IsoFile".to_owned()),
                friendly_app_name: Some("Windows Explorer".to_owned()),
            },
        );

        let settings = FileAssociationsSettings {
            enabled: Some(true),
            extensions: Some(vec![
                ".gz".into(),
                ".001".into(),
                ".tgz".into(),
                ".iso".into(),
            ]),
        };

        // Direct claim replaces dead PeaZip.GZ pointer cleanly on .gz.
        apply(&reg, exe, &settings, false).unwrap();
        assert_eq!(reg.get(&ext_key(".gz"), "").as_deref(), Some(PROG_ID));

        let st = status(&reg, exe, &settings, false);
        let find = |ext: &str| {
            st.extensions
                .iter()
                .find(|item| item.extension == ext)
                .unwrap()
        };

        // .gz has Hodoku direct claim (dead Bandizip UserChoice ignored).
        assert_eq!(find(".gz").owner_kind, ExtensionOwnerKind::HodokuDirect);
        assert_eq!(find(".gz").owner_label.as_deref(), Some("Hodoku"));
        assert!(find(".gz").can_direct_claim);

        // .001 reports HodokuDirect matching live shell Handler (stale Bandizip UserChoice ignored).
        assert_eq!(find(".001").owner_kind, ExtensionOwnerKind::HodokuDirect);
        assert_eq!(find(".001").owner_label.as_deref(), Some("Hodoku"));

        // .tgz reports Unclaimed when shell explicitly says None (+ Choose a default).
        assert_eq!(find(".tgz").owner_kind, ExtensionOwnerKind::Unclaimed);
        assert_eq!(find(".tgz").owner_label, None);

        // "Windows Explorer" normalizes to "Windows".
        assert_eq!(find(".iso").owner_kind, ExtensionOwnerKind::Other);
        assert_eq!(find(".iso").owner_label.as_deref(), Some("Windows"));
    }

    #[test]
    fn friendly_owner_names_resolve_builtins_registry_metadata_and_prefixes() {
        let reg = FakeRegistry::default();
        assert_eq!(friendly_owner_name(&reg, "CompressedFolder"), "Windows");
        assert_eq!(friendly_owner_name(&reg, "CABFolder"), "Windows");
        assert_eq!(friendly_owner_name(&reg, "ArchiveFolder"), "Windows");
        assert_eq!(friendly_owner_name(&reg, "Windows.IsoFile"), "Windows");
        assert_eq!(friendly_owner_name(&reg, "Bandizip.gz"), "Bandizip");
        assert_eq!(friendly_owner_name(&reg, "BandiView.cbz"), "BandiView");
        assert_eq!(friendly_owner_name(&reg, r"Applications\7zFM.exe"), "7zFM");
        assert_eq!(friendly_owner_name(&reg, PROG_ID), "Hodoku");
        assert_eq!(
            friendly_owner_name(&reg, r"Applications\Hodoku.exe"),
            "Hodoku"
        );

        reg.set(
            r"Software\Classes\CustomArc.zip\Application",
            "ApplicationName",
            "Custom Archiver",
        )
        .unwrap();
        assert_eq!(
            friendly_owner_name(&reg, "CustomArc.zip"),
            "Custom Archiver"
        );

        reg.set(
            r"Software\Classes\Indirect.zip\Application",
            "ApplicationName",
            "@%SystemRoot%\\res.dll,-1",
        )
        .unwrap();
        assert_eq!(friendly_owner_name(&reg, "Indirect.zip"), "Indirect");
    }
}
