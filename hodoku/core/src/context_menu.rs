//! Per-user Windows right-click context-menu registration under `HKCU\Software\Classes\SystemFileAssociations`.
//!
//! Writes either a cascading `Hodoku` submenu or direct `Hodoku.*` verbs depending on
//! `ContextMenuSettings`. Removing the menu deletes only keys whose owner (`HodokuExe` or command
//! executable) matches the current executable path, preserving another copy's registration (such
//! as installed vs portable) and unrelated shell extensions.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::settings::{ContextMenuAction, ContextMenuSettings};
use crate::unpack::context_menu_extensions;

/// Argument passed by the NSIS uninstaller to clean up context-menu keys for the installed copy.
pub const REMOVE_HANDLERS_ARG: &str = "--remove-handlers";

const APP_KEY: &str = r"Software\Hodoku";
const OWNER_VALUE: &str = "ContextMenuExe";
const VERB_OWNER_VALUE: &str = "HodokuExe";
const SUBMENU_VERB: &str = "Hodoku";
const DIRECT_VERB_PREFIX: &str = "Hodoku.";
const SFA_ROOT: &str = r"Software\Classes\SystemFileAssociations";
/// Windows `ECF_SEPARATORBEFORE` flag for `CommandFlags` (`REG_DWORD`) inserting a separator line above a submenu item.
const COMMAND_FLAGS_SEPARATOR_BEFORE: u32 = 0x20;

/// Current ownership state of Hodoku's Windows right-click context menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextMenuStatus {
    pub registered: bool,
    pub owned_by_this_copy: bool,
    pub holder_path: Option<String>,
}

/// Result of querying the OS shell for an extension's effective default handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellAssociation {
    /// OS shell query unavailable (tests without explicit override or non-Windows); fall back to registry inspection.
    FallbackToRegistry,
    /// OS shell confirms no default handler is assigned (`ERROR_NO_ASSOCIATION` / `+ Choose a default`).
    None,
    /// OS shell resolved a live default handler.
    Handler {
        prog_id: Option<String>,
        friendly_app_name: Option<String>,
    },
}

/// Abstract registry surface (HKCU text & DWORD values) so all logic is unit-tested without
/// touching the live Windows registry.
pub trait Registry: Send + Sync {
    fn get(&self, key: &str, name: &str) -> Option<String>;
    fn get_hklm(&self, _key: &str, _name: &str) -> Option<String> {
        None
    }
    fn key_exists(&self, key: &str) -> bool;
    fn key_exists_hklm(&self, _key: &str) -> bool {
        false
    }
    fn resolve_association(&self, _ext: &str) -> ShellAssociation {
        ShellAssociation::FallbackToRegistry
    }
    fn is_empty(&self, key: &str) -> bool;
    fn list_subkeys(&self, key: &str) -> Vec<String>;
    fn set(&self, key: &str, name: &str, data: &str) -> io::Result<()>;
    fn set_dword(&self, key: &str, name: &str, data: u32) -> io::Result<()>;
    fn remove_value(&self, key: &str, name: &str) -> io::Result<()>;
    fn remove_key(&self, key: &str) -> io::Result<()>;
    fn changed(&self);
}

fn sfa_ext_key(ext: &str) -> String {
    format!(r"{SFA_ROOT}\{ext}")
}

fn sfa_shell_key(ext: &str) -> String {
    format!(r"{SFA_ROOT}\{ext}\shell")
}

fn command_for(exe: &Path, action: ContextMenuAction) -> String {
    let delete_flag = if action.delete_after() {
        "--delete"
    } else {
        "--keep"
    };
    format!(
        "\"{}\" --extract --place {} {} \"%1\"",
        exe.display(),
        action.place_arg(),
        delete_flag
    )
}

pub(crate) fn icon_for(exe: &Path) -> String {
    format!("\"{}\",0", exe.display())
}

fn escape_mui_verb(label: &str) -> String {
    label.replace('&', "&&")
}

/// Locates the bundled red-dot delete icon beside `exe` (supporting portable, NSIS, and dev layouts).
pub fn find_delete_icon(exe: &Path) -> Option<PathBuf> {
    let exe_dir = exe.parent()?;
    for rel in [
        "resources/icons/hodoku-delete.ico",
        "_up_/resources/icons/hodoku-delete.ico",
        "hodoku-delete.ico",
    ] {
        let candidate = exe_dir.join(rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub(crate) fn exe_in_command(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => command.split(' ').next()?,
    };
    (!exe.is_empty()).then(|| PathBuf::from(exe))
}

fn normalized_path(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\")
        .unwrap_or(&text)
        .replace('/', r"\")
        .to_lowercase()
}

pub(crate) fn same_path(first: &Path, second: &Path) -> bool {
    normalized_path(first) == normalized_path(second)
}

fn is_hodoku_verb(name: &str) -> bool {
    name.eq_ignore_ascii_case(SUBMENU_VERB)
        || (name.len() > DIRECT_VERB_PREFIX.len()
            && name[..DIRECT_VERB_PREFIX.len()].eq_ignore_ascii_case(DIRECT_VERB_PREFIX))
}

fn verb_owner(registry: &dyn Registry, verb_key: &str) -> Option<PathBuf> {
    if let Some(owner) = registry
        .get(verb_key, VERB_OWNER_VALUE)
        .filter(|s| !s.is_empty())
    {
        return Some(PathBuf::from(owner));
    }
    if let Some(cmd) = registry.get(&format!(r"{verb_key}\command"), "")
        && let Some(exe) = exe_in_command(&cmd)
    {
        return Some(exe);
    }
    for sub in registry.list_subkeys(&format!(r"{verb_key}\shell")) {
        if let Some(cmd) = registry.get(&format!(r"{verb_key}\shell\{sub}\command"), "")
            && let Some(exe) = exe_in_command(&cmd)
        {
            return Some(exe);
        }
    }
    None
}

pub(crate) fn prune_if_empty(registry: &dyn Registry, key: &str) -> io::Result<()> {
    if registry.key_exists(key) && registry.is_empty(key) {
        registry.remove_key(key)?;
    }
    Ok(())
}

/// Applies `settings` to the current user's registry for `exe`.
///
/// When disabled or when every entry is turned off, removes only keys owned by `exe`.
/// When enabled with at least one entry, replaces any previous Hodoku keys on supported extensions
/// with the requested submenu or direct configuration.
pub fn apply(
    registry: &dyn Registry,
    exe: &Path,
    settings: &ContextMenuSettings,
    portable: bool,
) -> io::Result<()> {
    let delete_icon = find_delete_icon(exe);
    apply_with_delete_icon(registry, exe, delete_icon.as_deref(), settings, portable)
}

/// Applies `settings` using an explicit optional `delete_icon` path for Delete entries.
pub fn apply_with_delete_icon(
    registry: &dyn Registry,
    exe: &Path,
    delete_icon: Option<&Path>,
    settings: &ContextMenuSettings,
    portable: bool,
) -> io::Result<()> {
    let normalized = settings.clone().normalized();
    let enabled_actions: Vec<ContextMenuAction> = normalized
        .entries
        .iter()
        .filter(|entry| entry.enabled)
        .map(|entry| entry.action)
        .collect();

    if !normalized.is_enabled(portable) || enabled_actions.is_empty() {
        return unregister(registry, exe);
    }

    let exe_str = exe.display().to_string();
    let keep_icon = icon_for(exe);
    let delete_icon_value = delete_icon
        .map(|path| format!("\"{}\",0", path.display()))
        .unwrap_or_else(|| keep_icon.clone());

    for ext in context_menu_extensions() {
        let shell_key = sfa_shell_key(ext);
        for verb in registry.list_subkeys(&shell_key) {
            if is_hodoku_verb(&verb) {
                registry.remove_key(&format!(r"{shell_key}\{verb}"))?;
            }
        }

        if normalized.use_submenu {
            let root = format!(r"{shell_key}\{SUBMENU_VERB}");
            registry.set(&root, "MUIVerb", "Hodoku")?;
            registry.set(&root, "Icon", &keep_icon)?;
            registry.set(&root, "SubCommands", "")?;
            registry.set(&root, VERB_OWNER_VALUE, &exe_str)?;

            let mut saw_keep = false;
            let mut wrote_separator = false;
            for (idx, action) in enabled_actions.iter().enumerate() {
                let item_key = format!(r"{root}\shell\{idx:02}_{}", action.id());
                let icon = if action.delete_after() {
                    &delete_icon_value
                } else {
                    saw_keep = true;
                    &keep_icon
                };
                registry.set(&item_key, "MUIVerb", &escape_mui_verb(action.label()))?;
                registry.set(&item_key, "Icon", icon)?;
                if action.delete_after() && saw_keep && !wrote_separator {
                    registry.set_dword(
                        &item_key,
                        "CommandFlags",
                        COMMAND_FLAGS_SEPARATOR_BEFORE,
                    )?;
                    wrote_separator = true;
                }
                registry.set(
                    &format!(r"{item_key}\command"),
                    "",
                    &command_for(exe, *action),
                )?;
            }
        } else {
            for (idx, action) in enabled_actions.iter().enumerate() {
                let item_key = format!(r"{shell_key}\{DIRECT_VERB_PREFIX}{idx:02}_{}", action.id());
                let icon = if action.delete_after() {
                    &delete_icon_value
                } else {
                    &keep_icon
                };
                registry.set(&item_key, "MUIVerb", &escape_mui_verb(action.label()))?;
                registry.set(&item_key, "Icon", icon)?;
                registry.set(&item_key, VERB_OWNER_VALUE, &exe_str)?;
                registry.set(
                    &format!(r"{item_key}\command"),
                    "",
                    &command_for(exe, *action),
                )?;
            }
        }
    }

    registry.set(APP_KEY, OWNER_VALUE, &exe_str)?;
    registry.changed();
    Ok(())
}

/// Removes only Hodoku context-menu keys whose owner matches `exe`, leaving any other copy's keys
/// and unrelated shell extensions untouched.
pub fn unregister(registry: &dyn Registry, exe: &Path) -> io::Result<()> {
    for ext in context_menu_extensions() {
        let shell_key = sfa_shell_key(ext);
        for verb in registry.list_subkeys(&shell_key) {
            if !is_hodoku_verb(&verb) {
                continue;
            }
            let verb_key = format!(r"{shell_key}\{verb}");
            if verb_owner(registry, &verb_key).is_some_and(|holder| same_path(&holder, exe)) {
                registry.remove_key(&verb_key)?;
            }
        }
        prune_if_empty(registry, &shell_key)?;
        prune_if_empty(registry, &sfa_ext_key(ext))?;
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

/// Inspects current HKCU registration state relative to `exe`.
pub fn status(registry: &dyn Registry, exe: &Path) -> ContextMenuStatus {
    let zip_shell = sfa_shell_key(".zip");
    let found_verb = registry
        .list_subkeys(&zip_shell)
        .into_iter()
        .find(|verb| is_hodoku_verb(verb));

    let holder_path = found_verb
        .as_deref()
        .and_then(|verb| verb_owner(registry, &format!(r"{zip_shell}\{verb}")))
        .map(|p| p.display().to_string())
        .or_else(|| {
            found_verb
                .is_some()
                .then(|| registry.get(APP_KEY, OWNER_VALUE))
                .flatten()
        });

    let registered = found_verb.is_some();
    let owned_by_this_copy = holder_path
        .as_deref()
        .is_some_and(|holder| same_path(Path::new(holder), exe));

    ContextMenuStatus {
        registered,
        owned_by_this_copy,
        holder_path,
    }
}

/// Live Windows `HKEY_CURRENT_USER` registry adapter.
pub struct WindowsRegistry;

#[cfg(windows)]
mod windows {
    use std::io;
    use std::ptr;

    use windows_sys::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS,
    };
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD,
        REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey, RegCreateKeyExW,
        RegDeleteKeyValueW, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW,
        RegSetValueExW,
    };
    use windows_sys::Win32::UI::Shell::{
        ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_VERIFY, ASSOCSTR, ASSOCSTR_EXECUTABLE,
        ASSOCSTR_FRIENDLYAPPNAME, ASSOCSTR_PROGID, AssocQueryStringW, SHCNE_ASSOCCHANGED,
        SHCNF_IDLIST, SHChangeNotify, SHDeleteKeyW,
    };

    use super::{Registry, ShellAssociation, WindowsRegistry};

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    fn checked(status: u32) -> io::Result<()> {
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    }

    struct OpenKey(HKEY);

    impl OpenKey {
        fn read(key: &str) -> Option<Self> {
            Self::read_from(HKEY_CURRENT_USER, key)
        }

        fn read_from(root: HKEY, key: &str) -> Option<Self> {
            let key = wide(key);
            let mut handle: HKEY = ptr::null_mut();
            // SAFETY: `key` is NUL-terminated and outlives the call.
            let status = unsafe { RegOpenKeyExW(root, key.as_ptr(), 0, KEY_READ, &mut handle) };
            (status == ERROR_SUCCESS).then_some(Self(handle))
        }
    }

    impl Drop for OpenKey {
        fn drop(&mut self) {
            // SAFETY: `self.0` was opened by `OpenKey::read` and is closed once.
            unsafe { RegCloseKey(self.0) };
        }
    }

    fn get_reg_sz(root: HKEY, key: &str, name: &str) -> Option<String> {
        let key = wide(key);
        let name = wide(name);
        let mut size = 0u32;
        // SAFETY: `key` and `name` are NUL-terminated and live through both calls.
        unsafe {
            let status = RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut size,
            );
            if status != ERROR_SUCCESS {
                return None;
            }
            let mut data = vec![0u16; (size as usize).div_ceil(2)];
            let status = RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                ptr::null_mut(),
                data.as_mut_ptr().cast(),
                &mut size,
            );
            if status != ERROR_SUCCESS {
                return None;
            }
            let text: Vec<u16> = data.into_iter().take_while(|&c| c != 0).collect();
            Some(String::from_utf16_lossy(&text))
        }
    }

    fn assoc_query_string(ext: &str, kind: ASSOCSTR) -> Option<String> {
        let flags = ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_VERIFY;
        let assoc = wide(ext);
        let mut len = 0u32;
        // SAFETY: `assoc` is NUL-terminated and outlives both calls.
        unsafe {
            let hr = AssocQueryStringW(
                flags,
                kind,
                assoc.as_ptr(),
                ptr::null(),
                ptr::null_mut(),
                &mut len,
            );
            if (hr != 0 && hr != 1) || len == 0 {
                return None;
            }
            let mut buf = vec![0u16; len as usize];
            let hr = AssocQueryStringW(
                flags,
                kind,
                assoc.as_ptr(),
                ptr::null(),
                buf.as_mut_ptr(),
                &mut len,
            );
            if hr != 0 {
                return None;
            }
            let text: Vec<u16> = buf.into_iter().take_while(|&c| c != 0).collect();
            let value = String::from_utf16_lossy(&text).trim().to_owned();
            (!value.is_empty()).then_some(value)
        }
    }

    impl Registry for WindowsRegistry {
        fn get(&self, key: &str, name: &str) -> Option<String> {
            get_reg_sz(HKEY_CURRENT_USER, key, name)
        }

        fn get_hklm(&self, key: &str, name: &str) -> Option<String> {
            get_reg_sz(HKEY_LOCAL_MACHINE, key, name)
        }

        fn key_exists(&self, key: &str) -> bool {
            OpenKey::read(key).is_some()
        }

        fn key_exists_hklm(&self, key: &str) -> bool {
            OpenKey::read_from(HKEY_LOCAL_MACHINE, key).is_some()
        }

        fn resolve_association(&self, ext: &str) -> ShellAssociation {
            let prog_id = assoc_query_string(ext, ASSOCSTR_PROGID);
            let friendly_app_name = assoc_query_string(ext, ASSOCSTR_FRIENDLYAPPNAME);
            let executable = assoc_query_string(ext, ASSOCSTR_EXECUTABLE);

            let is_open_with = executable.as_deref().is_some_and(|path| {
                std::path::Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case("OpenWith.exe"))
            });
            let is_unknown = prog_id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case("Unknown"));

            if is_open_with || is_unknown || (prog_id.is_none() && friendly_app_name.is_none()) {
                return ShellAssociation::None;
            }

            ShellAssociation::Handler {
                prog_id,
                friendly_app_name,
            }
        }

        fn is_empty(&self, key: &str) -> bool {
            let Some(open) = OpenKey::read(key) else {
                return true;
            };
            let (mut subkeys, mut values) = (0u32, 0u32);
            // SAFETY: `open.0` is valid and optional out-pointers are null.
            let status = unsafe {
                RegQueryInfoKeyW(
                    open.0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                    &mut subkeys,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    &mut values,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            status == ERROR_SUCCESS && subkeys == 0 && values == 0
        }

        fn list_subkeys(&self, key: &str) -> Vec<String> {
            let Some(open) = OpenKey::read(key) else {
                return Vec::new();
            };
            let mut result = Vec::new();
            let mut index = 0u32;
            loop {
                let mut buf = vec![0u16; 260];
                let mut len = buf.len() as u32;
                // SAFETY: `buf` has capacity `len` u16 elements and `open.0` is open for reading.
                let status = unsafe {
                    RegEnumKeyExW(
                        open.0,
                        index,
                        buf.as_mut_ptr(),
                        &mut len,
                        ptr::null(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                        ptr::null_mut(),
                    )
                };
                if status == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if status != ERROR_SUCCESS {
                    break;
                }
                result.push(String::from_utf16_lossy(&buf[..len as usize]));
                index += 1;
            }
            result
        }

        fn set(&self, key: &str, name: &str, data: &str) -> io::Result<()> {
            let key = wide(key);
            let name = wide(name);
            let data = wide(data);
            let mut handle: HKEY = ptr::null_mut();
            // SAFETY: strings are NUL-terminated and outlive the calls; handle is closed once.
            unsafe {
                checked(RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    0,
                    ptr::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_WRITE,
                    ptr::null(),
                    &mut handle,
                    ptr::null_mut(),
                ))?;
                let written = checked(RegSetValueExW(
                    handle,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    data.as_ptr().cast(),
                    (data.len() * 2) as u32,
                ));
                RegCloseKey(handle);
                written
            }
        }

        fn set_dword(&self, key: &str, name: &str, data: u32) -> io::Result<()> {
            let key = wide(key);
            let name = wide(name);
            let bytes = data.to_le_bytes();
            let mut handle: HKEY = ptr::null_mut();
            // SAFETY: strings are NUL-terminated and outlive the calls; handle is closed once.
            unsafe {
                checked(RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    0,
                    ptr::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_WRITE,
                    ptr::null(),
                    &mut handle,
                    ptr::null_mut(),
                ))?;
                let written = checked(RegSetValueExW(
                    handle,
                    name.as_ptr(),
                    0,
                    REG_DWORD,
                    bytes.as_ptr(),
                    bytes.len() as u32,
                ));
                RegCloseKey(handle);
                written
            }
        }

        fn remove_value(&self, key: &str, name: &str) -> io::Result<()> {
            let key = wide(key);
            let name = wide(name);
            // SAFETY: strings are NUL-terminated and outlive the call.
            let status =
                unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            checked(status)
        }

        fn remove_key(&self, key: &str) -> io::Result<()> {
            let key = wide(key);
            // SAFETY: string is NUL-terminated and outlives the call.
            let status = unsafe { SHDeleteKeyW(HKEY_CURRENT_USER, key.as_ptr()) };
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            checked(status)
        }

        fn changed(&self) {
            // SAFETY: `SHCNE_ASSOCCHANGED` accepts null item pointers.
            unsafe {
                SHChangeNotify(
                    SHCNE_ASSOCCHANGED as i32,
                    SHCNF_IDLIST,
                    ptr::null(),
                    ptr::null(),
                )
            };
        }
    }
}

#[cfg(not(windows))]
impl Registry for WindowsRegistry {
    fn get(&self, _key: &str, _name: &str) -> Option<String> {
        None
    }
    fn key_exists(&self, _key: &str) -> bool {
        false
    }
    fn is_empty(&self, _key: &str) -> bool {
        true
    }
    fn list_subkeys(&self, _key: &str) -> Vec<String> {
        Vec::new()
    }
    fn set(&self, _key: &str, _name: &str, _data: &str) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    fn set_dword(&self, _key: &str, _name: &str, _data: u32) -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::Unsupported))
    }
    fn remove_value(&self, _key: &str, _name: &str) -> io::Result<()> {
        Ok(())
    }
    fn remove_key(&self, _key: &str) -> io::Result<()> {
        Ok(())
    }
    fn changed(&self) {}
}

#[cfg(test)]
pub(crate) use tests::FakeRegistry;

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Mutex;

    use super::*;
    use crate::settings::ContextMenuEntry;

    #[derive(Default)]
    pub(crate) struct FakeRegistry {
        keys: Mutex<BTreeMap<String, BTreeMap<String, String>>>,
        hklm: Mutex<BTreeMap<String, BTreeMap<String, String>>>,
        shell_assocs: Mutex<BTreeMap<String, ShellAssociation>>,
        dwords: Mutex<BTreeMap<String, BTreeMap<String, u32>>>,
        changes: Mutex<u32>,
    }

    impl FakeRegistry {
        fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, BTreeMap<String, String>>> {
            self.keys
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        }

        pub(crate) fn set_hklm(&self, key: &str, name: &str, data: &str) {
            let lower = key.to_lowercase();
            let mut guard = self
                .hklm
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut built = String::new();
            for segment in lower.split('\\') {
                if !built.is_empty() {
                    built.push('\\');
                }
                built.push_str(segment);
                guard.entry(built.clone()).or_default();
            }
            guard
                .entry(lower)
                .or_default()
                .insert(name.to_lowercase(), data.to_owned());
        }

        pub(crate) fn set_shell_association(&self, ext: &str, assoc: ShellAssociation) {
            self.shell_assocs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(ext.to_lowercase(), assoc);
        }

        fn get_dword(&self, key: &str, name: &str) -> Option<u32> {
            self.dwords
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&key.to_lowercase())?
                .get(&name.to_lowercase())
                .copied()
        }
    }

    impl Registry for FakeRegistry {
        fn get(&self, key: &str, name: &str) -> Option<String> {
            self.lock()
                .get(&key.to_lowercase())?
                .get(&name.to_lowercase())
                .cloned()
        }

        fn get_hklm(&self, key: &str, name: &str) -> Option<String> {
            self.hklm
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&key.to_lowercase())?
                .get(&name.to_lowercase())
                .cloned()
        }

        fn key_exists(&self, key: &str) -> bool {
            self.lock().contains_key(&key.to_lowercase())
        }

        fn key_exists_hklm(&self, key: &str) -> bool {
            self.hklm
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains_key(&key.to_lowercase())
        }

        fn resolve_association(&self, ext: &str) -> ShellAssociation {
            self.shell_assocs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&ext.to_lowercase())
                .cloned()
                .unwrap_or(ShellAssociation::FallbackToRegistry)
        }

        fn is_empty(&self, key: &str) -> bool {
            let lower = key.to_lowercase();
            let prefix = format!(r"{lower}\");
            let guard = self.lock();
            if guard.get(&lower).is_some_and(|values| !values.is_empty()) {
                return false;
            }
            if guard.keys().any(|k| k.starts_with(&prefix)) {
                return false;
            }
            drop(guard);
            let dwords = self
                .dwords
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            !dwords.get(&lower).is_some_and(|values| !values.is_empty())
                && !dwords.keys().any(|k| k.starts_with(&prefix))
        }

        fn list_subkeys(&self, key: &str) -> Vec<String> {
            let prefix = format!(r"{}\", key.to_lowercase());
            let mut direct = BTreeSet::new();
            for existing in self.lock().keys() {
                if let Some(rest) = existing.strip_prefix(&prefix) {
                    let child = rest.split('\\').next().unwrap_or(rest);
                    if !child.is_empty() {
                        direct.insert(child.to_owned());
                    }
                }
            }
            direct.into_iter().collect()
        }

        fn set(&self, key: &str, name: &str, data: &str) -> io::Result<()> {
            let lower = key.to_lowercase();
            let mut guard = self.lock();
            // Ensure ancestor keys exist, matching Windows RegCreateKeyExW behavior.
            let mut built = String::new();
            for segment in lower.split('\\') {
                if !built.is_empty() {
                    built.push('\\');
                }
                built.push_str(segment);
                guard.entry(built.clone()).or_default();
            }
            guard
                .entry(lower)
                .or_default()
                .insert(name.to_lowercase(), data.to_owned());
            Ok(())
        }

        fn set_dword(&self, key: &str, name: &str, data: u32) -> io::Result<()> {
            let lower = key.to_lowercase();
            let mut guard = self.lock();
            let mut built = String::new();
            for segment in lower.split('\\') {
                if !built.is_empty() {
                    built.push('\\');
                }
                built.push_str(segment);
                guard.entry(built.clone()).or_default();
            }
            drop(guard);
            self.dwords
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .entry(lower)
                .or_default()
                .insert(name.to_lowercase(), data);
            Ok(())
        }

        fn remove_value(&self, key: &str, name: &str) -> io::Result<()> {
            if let Some(values) = self.lock().get_mut(&key.to_lowercase()) {
                values.remove(&name.to_lowercase());
            }
            Ok(())
        }

        fn remove_key(&self, key: &str) -> io::Result<()> {
            let lower = key.to_lowercase();
            let prefix = format!(r"{lower}\");
            self.lock()
                .retain(|k, _| k != &lower && !k.starts_with(&prefix));
            Ok(())
        }

        fn changed(&self) {
            *self
                .changes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) += 1;
        }
    }

    #[test]
    fn registers_six_entry_submenu_across_single_dot_and_split_extensions() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");
        let settings = ContextMenuSettings::default();

        apply(&reg, exe, &settings, false).unwrap();

        let exts = context_menu_extensions();
        assert!(exts.contains(&".zip"));
        assert!(exts.contains(&".7z"));
        assert!(exts.contains(&".rar"));
        assert!(exts.contains(&".gz"));
        assert!(exts.contains(&".001"));
        assert!(exts.contains(&".r00"));
        assert!(exts.contains(&".z01"));
        assert!(!exts.contains(&".tar.gz"));

        let root = r"Software\Classes\SystemFileAssociations\.zip\shell\Hodoku";
        assert_eq!(reg.get(root, "MUIVerb").as_deref(), Some("Hodoku"));
        assert_eq!(reg.get(root, "SubCommands").as_deref(), Some(""));
        assert_eq!(
            reg.get(root, VERB_OWNER_VALUE).as_deref(),
            Some(r"C:\Apps\Hodoku\Hodoku.exe")
        );

        let items = reg.list_subkeys(&format!(r"{root}\shell"));
        assert_eq!(items.len(), 6);
        assert_eq!(
            reg.get(&format!(r"{root}\shell\00_smart_keep"), "MUIVerb")
                .as_deref(),
            Some("Extract Smart")
        );
        assert_eq!(
            reg.get(&format!(r"{root}\shell\05_here_delete\command"), "")
                .as_deref(),
            Some(r#""C:\Apps\Hodoku\Hodoku.exe" --extract --place here --delete "%1""#)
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
    fn switching_to_direct_and_reordering_leaves_no_stale_keys() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");
        apply(&reg, exe, &ContextMenuSettings::default(), false).unwrap();

        let direct = ContextMenuSettings {
            enabled: Some(true),
            use_submenu: false,
            entries: vec![
                ContextMenuEntry {
                    action: ContextMenuAction::HereDelete,
                    enabled: true,
                },
                ContextMenuEntry {
                    action: ContextMenuAction::SmartKeep,
                    enabled: false,
                },
                ContextMenuEntry {
                    action: ContextMenuAction::FolderKeep,
                    enabled: true,
                },
            ],
        };
        apply(&reg, exe, &direct, false).unwrap();

        let shell = r"Software\Classes\SystemFileAssociations\.zip\shell";
        assert!(!reg.key_exists(&format!(r"{shell}\Hodoku")));
        let verbs = reg.list_subkeys(shell);
        // 2 explicitly enabled + 3 omitted actions appended as enabled by normalized() = 5 direct verbs.
        assert_eq!(verbs.len(), 5);
        assert_eq!(
            reg.get(&format!(r"{shell}\Hodoku.00_here_delete"), "MUIVerb")
                .as_deref(),
            Some("Extract Here && Delete")
        );
    }

    #[test]
    fn delete_entries_escape_ampersand_use_red_dot_icon_and_separator_flag() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");
        let delete_ico = Path::new(r"C:\Apps\Hodoku\resources\icons\hodoku-delete.ico");

        apply_with_delete_icon(
            &reg,
            exe,
            Some(delete_ico),
            &ContextMenuSettings::default(),
            false,
        )
        .unwrap();

        let root = r"Software\Classes\SystemFileAssociations\.zip\shell\Hodoku\shell";
        // Keep entry uses main exe icon and has no separator.
        assert_eq!(
            reg.get(&format!(r"{root}\00_smart_keep"), "Icon")
                .as_deref(),
            Some(r#""C:\Apps\Hodoku\Hodoku.exe",0"#)
        );
        assert_eq!(
            reg.get_dword(&format!(r"{root}\00_smart_keep"), "CommandFlags"),
            None
        );

        // First delete entry after keep gets escaped &&, red-dot icon, and ECF_SEPARATORBEFORE (0x20).
        assert_eq!(
            reg.get(&format!(r"{root}\03_smart_delete"), "MUIVerb")
                .as_deref(),
            Some("Extract Smart && Delete")
        );
        assert_eq!(
            reg.get(&format!(r"{root}\03_smart_delete"), "Icon")
                .as_deref(),
            Some(r#""C:\Apps\Hodoku\resources\icons\hodoku-delete.ico",0"#)
        );
        assert_eq!(
            reg.get_dword(&format!(r"{root}\03_smart_delete"), "CommandFlags"),
            Some(0x20)
        );
        // Subsequent delete entries do NOT get another separator line.
        assert_eq!(
            reg.get_dword(&format!(r"{root}\04_folder_delete"), "CommandFlags"),
            None
        );

        // When only delete entries are enabled, no leading separator is written.
        let delete_only = ContextMenuSettings {
            enabled: Some(true),
            use_submenu: true,
            entries: vec![
                ContextMenuEntry {
                    action: ContextMenuAction::SmartKeep,
                    enabled: false,
                },
                ContextMenuEntry {
                    action: ContextMenuAction::FolderKeep,
                    enabled: false,
                },
                ContextMenuEntry {
                    action: ContextMenuAction::HereKeep,
                    enabled: false,
                },
                ContextMenuEntry {
                    action: ContextMenuAction::SmartDelete,
                    enabled: true,
                },
                ContextMenuEntry {
                    action: ContextMenuAction::FolderDelete,
                    enabled: true,
                },
                ContextMenuEntry {
                    action: ContextMenuAction::HereDelete,
                    enabled: true,
                },
            ],
        };
        apply_with_delete_icon(&reg, exe, Some(delete_ico), &delete_only, false).unwrap();
        assert_eq!(
            reg.get_dword(&format!(r"{root}\00_smart_delete"), "CommandFlags"),
            None
        );
    }

    #[test]
    fn all_entries_off_removes_menu_completely() {
        let reg = FakeRegistry::default();
        let exe = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");
        apply(&reg, exe, &ContextMenuSettings::default(), false).unwrap();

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
        };
        apply(&reg, exe, &all_off, false).unwrap();

        assert!(!status(&reg, exe).registered);
        assert!(!reg.key_exists(APP_KEY));
        assert!(!reg.key_exists(r"Software\Classes\SystemFileAssociations\.zip\shell\Hodoku"));
    }

    #[test]
    fn unregister_preserves_other_copy_and_unrelated_verbs() {
        let reg = FakeRegistry::default();
        let installed = Path::new(r"C:\Apps\Hodoku\Hodoku.exe");
        let portable = Path::new(r"D:\Portable\Hodoku\Hodoku.exe");

        // Unrelated sibling shell extension on .zip.
        reg.set(
            r"Software\Classes\SystemFileAssociations\.zip\shell\OtherApp",
            "MUIVerb",
            "Other Tool",
        )
        .unwrap();

        apply(&reg, installed, &ContextMenuSettings::default(), false).unwrap();
        // Portable copy unregisters: must NOT delete installed copy's keys or OtherApp.
        unregister(&reg, portable).unwrap();
        assert!(status(&reg, installed).registered);
        assert!(!status(&reg, portable).owned_by_this_copy);
        assert!(reg.key_exists(r"Software\Classes\SystemFileAssociations\.zip\shell\OtherApp"));

        // Installed copy unregisters: deletes only its own keys; OtherApp survives.
        unregister(&reg, installed).unwrap();
        assert!(!status(&reg, installed).registered);
        assert!(!reg.key_exists(APP_KEY));
        assert!(reg.key_exists(r"Software\Classes\SystemFileAssociations\.zip\shell\OtherApp"));
    }
}
