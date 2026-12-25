//! System clutter filtering during archive listing and extraction.
//!
//! `Thumbs.db`, `.DS_Store`, and `__MACOSX` folders are skipped; `desktop.ini` is intentionally kept.

/// 7-Zip exclusion switches matching `is_clutter`.
pub const SEVENZ_CLUTTER_EXCLUDES: [&str; 3] = ["-xr!Thumbs.db", "-xr!.DS_Store", "-xr!__MACOSX"];

/// Returns `true` when `entry_path` is OS metadata clutter that Hodoku skips.
///
/// Always keeps `desktop.ini`.
pub fn is_clutter(entry_path: &str) -> bool {
    let mut last: Option<&str> = None;
    for segment in entry_path.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment.eq_ignore_ascii_case("__MACOSX") {
            return true;
        }
        last = Some(segment);
    }
    let Some(name) = last else {
        return false;
    };
    name.eq_ignore_ascii_case("Thumbs.db") || name.eq_ignore_ascii_case(".DS_Store")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_macos_and_thumbs_but_keeps_desktop_ini() {
        assert!(is_clutter("Thumbs.db"));
        assert!(is_clutter("folder/thumbs.DB"));
        assert!(is_clutter(".DS_Store"));
        assert!(is_clutter("a/b/.ds_store"));
        assert!(is_clutter("__MACOSX"));
        assert!(is_clutter("__MACOSX/._file.txt"));
        assert!(is_clutter("album/__macosx/foo/bar.png"));

        assert!(!is_clutter("desktop.ini"));
        assert!(!is_clutter("folder/Desktop.INI"));
        assert!(!is_clutter("album/01.jpg"));
        assert!(!is_clutter("album/thumbs.db.bak"));
    }
}
