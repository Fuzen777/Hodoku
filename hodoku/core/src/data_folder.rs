//! Resolves Hodoku's data folder (installed vs portable via `.meta.json` and legacy `.portable.txt`).
//!
//! Note: the shared archive passwords list (`passwords::PasswordStore`) always lives in
//! `%LocalAppData%\Hodoku\archive-passwords.txt`, even for portable copies.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub use fuzen_launch::meta::{
    DATA_FOLDER_NAME as PORTABLE_DATA_FOLDER, DataLocationKind, InstallStatus, META_FILE_NAME,
    migrate_legacy_portable_markers, resolve_data_location,
};

/// Legacy marker file placed beside `Hodoku.exe` to turn a build into a portable copy.
pub const PORTABLE_MARKER: &str = ".portable.txt";

/// Optional environment variable overriding the data folder in debug builds and tests.
pub const ENV_OVERRIDE: &str = "HODOKU_DATA_DIR";

static PORTABLE_ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Returns the folder holding `exe` if `.meta.json` specifies `dataLocation: "local"` or if a
/// `data\` folder / legacy `.portable.txt` sits beside it.
pub fn portable_folder_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if let Ok(Some(meta)) = fuzen_launch::meta::read_meta(dir) {
        return match meta.data_location {
            Some(DataLocationKind::Local) => Some(dir.to_path_buf()),
            Some(DataLocationKind::AppData) => None,
            None => dir
                .join(PORTABLE_DATA_FOLDER)
                .is_dir()
                .then(|| dir.to_path_buf()),
        };
    }
    (dir.join(PORTABLE_MARKER).is_file() || dir.join(PORTABLE_DATA_FOLDER).is_dir())
        .then(|| dir.to_path_buf())
}

/// Records the active local-data root folder once at startup.
pub fn set_portable_folder(folder: PathBuf) {
    let _ = PORTABLE_ROOT.set(Some(folder));
}

/// Returns the active local-data root folder when running with data beside `Hodoku.exe`.
pub fn portable_folder() -> Option<&'static Path> {
    PORTABLE_ROOT.get().and_then(|opt| opt.as_deref())
}

/// Resolves Hodoku's data folder:
/// 1. Local data folder (`<exe_dir>\data`) when configured via `.meta.json` / legacy marker.
/// 2. `HODOKU_DATA_DIR` in debug builds (never overrides release installs).
/// 3. `%LocalAppData%\Hodoku`, or the folder of Hodoku Dev.
pub fn resolve(debug_build: bool, app_local_data_dir: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(root) = portable_folder() {
        return Some(root.join(PORTABLE_DATA_FOLDER));
    }
    if debug_build
        && let Some(env_dir) = std::env::var_os(ENV_OVERRIDE)
        && !env_dir.is_empty()
    {
        return Some(PathBuf::from(env_dir));
    }
    if let Some(dir) = app_local_data_dir {
        return Some(dir);
    }
    dirs::data_local_dir().map(|dir| dir.join(crate::channel::PASSWORDS_FOLDER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use fuzen_launch::meta::{AppMeta, InstallKind, write_meta_atomic};
    use std::fs;

    #[test]
    fn detects_portable_marker_and_meta_beside_exe() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Hodoku.exe");
        assert_eq!(portable_folder_of(&exe), None);

        fs::write(dir.path().join(PORTABLE_MARKER), b"portable").unwrap();
        assert_eq!(portable_folder_of(&exe), Some(dir.path().to_path_buf()));

        let meta = AppMeta {
            install_kind: Some(InstallKind::Portable),
            data_location: Some(DataLocationKind::AppData),
            ..AppMeta::default()
        };
        write_meta_atomic(dir.path(), &meta).unwrap();
        assert_eq!(portable_folder_of(&exe), None);

        let local_meta = AppMeta {
            install_kind: Some(InstallKind::Portable),
            data_location: Some(DataLocationKind::Local),
            ..AppMeta::default()
        };
        write_meta_atomic(dir.path(), &local_meta).unwrap();
        assert_eq!(portable_folder_of(&exe), Some(dir.path().to_path_buf()));
    }
}
