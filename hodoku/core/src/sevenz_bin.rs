//! Locates the bundled `7z.exe` binary (or an override / system install fallback).

use std::path::{Path, PathBuf};

/// Environment variable overriding the `7z.exe` location.
pub const ENV_OVERRIDE: &str = "HODOKU_7Z_PATH";

/// Finds `7z.exe` in priority order:
/// 1. Explicit `override_path`
/// 2. `HODOKU_7Z_PATH` environment variable
/// 3. Next to the current executable (`7z.exe`, `resources/7z/7z.exe`, `bin/7z.exe`)
/// 4. Ancestor directories of the current executable or `hodoku-core` manifest dir
/// 5. `7z` on `PATH` or `C:\Program Files\7-Zip\7z.exe`
pub fn find_7z(override_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(explicit) = override_path
        && explicit.is_file()
    {
        return Some(explicit.to_path_buf());
    }

    if let Some(env_path) = std::env::var_os(ENV_OVERRIDE)
        && !env_path.is_empty()
    {
        let path = PathBuf::from(env_path);
        if path.is_file() {
            return Some(path);
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        for rel in ["7z.exe", "resources/7z/7z.exe", "bin/7z.exe"] {
            let candidate = exe_dir.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        if let Some(found) = search_ancestors(exe_dir) {
            return Some(found);
        }
    }

    if let Some(found) = search_ancestors(Path::new(env!("CARGO_MANIFEST_DIR"))) {
        return Some(found);
    }

    if let Ok(on_path) = which::which("7z")
        && on_path.is_file()
    {
        return Some(on_path);
    }

    #[cfg(windows)]
    {
        let program_files = PathBuf::from(r"C:\Program Files\7-Zip\7z.exe");
        if program_files.is_file() {
            return Some(program_files);
        }
    }

    None
}

fn search_ancestors(start: &Path) -> Option<PathBuf> {
    for ancestor in start.ancestors() {
        for rel in ["resources/7z/7z.exe", "hodoku/resources/7z/7z.exe"] {
            let candidate = ancestor.join(rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_bundled_seven_zip() {
        let found = find_7z(None).expect("bundled 7z.exe should be found");
        assert!(found.is_file());
    }
}
