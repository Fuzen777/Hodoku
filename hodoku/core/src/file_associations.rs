//! Per-user Windows Default Apps file-association registration under `HKCU`.
//!
//! Registers a `Hodoku.Archive` ProgID, `Applications\Hodoku.exe` open handler,
//! `OpenWithProgids` entries, `Software\Hodoku\Capabilities`, and `RegisteredApplications\Hodoku`
//! across all supported archive extensions (`context_menu_extensions()`), with ownership-safe
//! cleanup so another copy's registration (such as installed vs portable) and unrelated apps are
//! preserved.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::context_menu::{Registry, exe_in_command, icon_for, prune_if_empty, same_path};
use crate::settings::FileAssociationsSettings;
use crate::unpack::context_menu_extensions;

pub const PROG_ID: &str = "Hodoku.Archive";
const PROG_ID_KEY: &str = r"Software\Classes\Hodoku.Archive";
const APP_EXEC_KEY: &str = r"Software\Classes\Applications\Hodoku.exe";
const APP_KEY: &str = r"Software\Hodoku";
const CAPABILITIES_KEY: &str = r"Software\Hodoku\Capabilities";
const CAPABILITIES_ASSOC_KEY: &str = r"Software\Hodoku\Capabilities\FileAssociations";
const REGISTERED_APPS_KEY: &str = r"Software\RegisteredApplications";
const REGISTERED_APP_NAME: &str = "Hodoku";
const OWNER_VALUE: &str = "FileAssociationsExe";
const KEY_OWNER_VALUE: &str = "HodokuExe";

/// Current ownership state of Hodoku's Windows Default Apps file-association registration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileAssociationsStatus {
    pub registered: bool,
    pub owned_by_this_copy: bool,
    pub holder_path: Option<String>,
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

/// Applies `settings` to the current user's HKCU Default Apps registry keys for `exe`.
///
/// When disabled, delegates to [`unregister`], removing only keys owned by `exe`.
pub fn apply(
    registry: &dyn Registry,
    exe: &Path,
    settings: &FileAssociationsSettings,
    portable: bool,
) -> io::Result<()> {
    if !settings.is_enabled(portable) {
        return unregister(registry, exe);
    }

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

    for ext in context_menu_extensions() {
        registry.set(&format!(r"{APP_EXEC_KEY}\SupportedTypes"), ext, "")?;
        registry.set(&open_with_progids_key(ext), PROG_ID, "")?;
        registry.set(CAPABILITIES_ASSOC_KEY, ext, PROG_ID)?;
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
/// unrelated `OpenWithProgids` values, and context-menu ownership untouched.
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

/// Inspects current HKCU file-association registration state relative to `exe`.
pub fn status(registry: &dyn Registry, exe: &Path) -> FileAssociationsStatus {
    let registered = registry.key_exists(PROG_ID_KEY)
        || registry
            .get(REGISTERED_APPS_KEY, REGISTERED_APP_NAME)
            .is_some();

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

    FileAssociationsStatus {
        registered,
        owned_by_this_copy,
        holder_path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context_menu::FakeRegistry;

    #[test]
    fn registers_progid_applications_open_with_and_capabilities() {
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

        for ext in [".zip", ".7z", ".rar", ".gz", ".001", ".r00", ".z01"] {
            assert!(context_menu_extensions().contains(&ext));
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
        }

        assert_eq!(
            reg.get(CAPABILITIES_KEY, "ApplicationName").as_deref(),
            Some("Hodoku")
        );
        assert_eq!(
            reg.get(REGISTERED_APPS_KEY, REGISTERED_APP_NAME).as_deref(),
            Some(CAPABILITIES_KEY)
        );

        let st = status(&reg, exe);
        assert!(st.registered);
        assert!(st.owned_by_this_copy);
        assert_eq!(
            st.holder_path.as_deref(),
            Some(r"C:\Apps\Hodoku\Hodoku.exe")
        );
    }

    #[test]
    fn defaults_on_for_installed_and_off_for_portable() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"D:\Portable\Hodoku\Hodoku.exe");
        let defaults = FileAssociationsSettings::default();

        // Portable default is off -> does not register.
        apply(&reg, exe, &defaults, true).unwrap();
        assert!(!status(&reg, exe).registered);

        // Explicit opt-in registers portable copy.
        apply(
            &reg,
            exe,
            &FileAssociationsSettings {
                enabled: Some(true),
            },
            true,
        )
        .unwrap();
        let st = status(&reg, exe);
        assert!(st.registered);
        assert!(st.owned_by_this_copy);

        // Explicit opt-out removes it.
        apply(
            &reg,
            exe,
            &FileAssociationsSettings {
                enabled: Some(false),
            },
            true,
        )
        .unwrap();
        assert!(!status(&reg, exe).registered);
    }

    #[test]
    fn unregister_respects_ownership_and_preserves_other_keys_and_context_menu() {
        let reg = FakeRegistry::default();
        let installed = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");
        let portable = Path::new(r"D:\Portable\Hodoku\Hodoku.exe");

        // Unrelated app OpenWithProgids value and context-menu owner marker.
        reg.set(&open_with_progids_key(".zip"), "OtherApp.Archive", "")
            .unwrap();
        reg.set(APP_KEY, "ContextMenuExe", r"C:\Apps\Hodoku\Hodoku.exe")
            .unwrap();

        apply(&reg, installed, &FileAssociationsSettings::default(), false).unwrap();

        // Portable copy cannot unregister installed copy's keys.
        unregister(&reg, portable).unwrap();
        let st_portable = status(&reg, portable);
        assert!(st_portable.registered);
        assert!(!st_portable.owned_by_this_copy);
        assert_eq!(
            st_portable.holder_path.as_deref(),
            Some(r"C:\Apps\Hodoku\Hodoku.exe")
        );
        assert!(reg.key_exists(PROG_ID_KEY));
        assert!(reg.key_exists(CAPABILITIES_KEY));

        // Installed copy unregisters cleanly while preserving OtherApp and ContextMenuExe.
        unregister(&reg, installed).unwrap();
        assert!(!status(&reg, installed).registered);
        assert!(!reg.key_exists(PROG_ID_KEY));
        assert!(!reg.key_exists(APP_EXEC_KEY));
        assert!(!reg.key_exists(CAPABILITIES_KEY));
        assert_eq!(reg.get(REGISTERED_APPS_KEY, REGISTERED_APP_NAME), None);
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
}
