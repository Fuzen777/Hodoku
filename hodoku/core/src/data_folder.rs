//! Resolves Hodoku's data folder (installed vs portable via `.portable.txt`).
//!
//! Note: the shared archive passwords list (`passwords::PasswordStore`) always lives in
//! `%LocalAppData%\Hodoku\archive-passwords.txt`, even for portable copies.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Marker file placed beside `Hodoku.exe` to turn a build into a portable copy.
pub const PORTABLE_MARKER: &str = ".portable.txt";

/// Folder created beside a portable `Hodoku.exe` for `settings.json` and app state.
pub const PORTABLE_DATA_FOLDER: &str = "data";

/// Optional environment variable overriding the data folder in debug builds and tests.
pub const ENV_OVERRIDE: &str = "HODOKU_DATA_DIR";

static PORTABLE_ROOT: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Returns the folder holding `exe` if `PORTABLE_MARKER` sits beside it.
pub fn portable_folder_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    dir.join(PORTABLE_MARKER)
        .is_file()
        .then(|| dir.to_path_buf())
}

/// Records the active portable root folder once at startup.
pub fn set_portable_folder(folder: PathBuf) {
    let _ = PORTABLE_ROOT.set(Some(folder));
}

/// Returns the active portable root folder when running in portable mode.
pub fn portable_folder() -> Option<&'static Path> {
    PORTABLE_ROOT.get().and_then(|opt| opt.as_deref())
}

/// Resolves Hodoku's data folder:
/// 1. Portable folder (`<exe_dir>\data`) when `PORTABLE_MARKER` is set.
/// 2. `HODOKU_DATA_DIR` in debug builds (never overrides release installs).
/// 3. `%LocalAppData%\Hodoku`.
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
    dirs::data_local_dir().map(|dir| dir.join("Hodoku"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn detects_portable_marker_beside_exe() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Hodoku.exe");
        assert_eq!(portable_folder_of(&exe), None);

        fs::write(dir.path().join(PORTABLE_MARKER), b"portable").unwrap();
        assert_eq!(portable_folder_of(&exe), Some(dir.path().to_path_buf()));
    }
}
