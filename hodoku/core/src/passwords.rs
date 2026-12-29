//! Shared plain-text list of archive passwords stored in `%LocalAppData%\Hodoku\archive-passwords.txt`.
//!
//! Designed so Hodoku and (later) Tsundoku and Kotodama can read and update the same file without
//! losing entries when multiple windows or processes save at once.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::atomic_file::write_atomically;

/// Prefix identifying the file's header comment on line 1.
pub const HEADER_PREFIX: &str = "# Hodoku Archive Passwords";

/// Canonical first line written to the passwords file, marking it as archive passwords only.
pub const FILE_HEADER: &str =
    "# Hodoku Archive Passwords (archive passwords only — one per line, most recently used first)";

/// Environment variable overriding the default passwords file location (useful for CLI/testing).
pub const ENV_OVERRIDE: &str = "HODOKU_PASSWORDS_FILE";

/// File name inside the folder of `%LocalAppData%` that holds it (`channel::PASSWORDS_FOLDER`).
const FILE_NAME: &str = "archive-passwords.txt";

/// Handle to the plain-text archive passwords file with cross-process locking and atomic writes.
#[derive(Debug, Clone)]
pub struct PasswordStore {
    path: PathBuf,
}

impl PasswordStore {
    /// Default shared path (`%LocalAppData%\Hodoku\archive-passwords.txt`), honoring `HODOKU_PASSWORDS_FILE`
    /// when set and non-empty. Always uses LocalAppData, even for portable copies. Hodoku Dev has its own list.
    pub fn default_path() -> io::Result<PathBuf> {
        if let Some(override_path) = std::env::var_os(ENV_OVERRIDE)
            && !override_path.is_empty()
        {
            return Ok(PathBuf::from(override_path));
        }
        let local_app_data = dirs::data_local_dir().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "couldn't determine the local application data folder",
            )
        })?;
        Ok(local_app_data
            .join(crate::channel::PASSWORDS_FOLDER)
            .join(FILE_NAME))
    }

    /// Opens the store at the default shared location.
    pub fn open_default() -> io::Result<Self> {
        Ok(Self::at(Self::default_path()?))
    }

    /// Opens a store backed by an explicit file path.
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Path to the backing plain-text passwords file.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the current ordered password list (most recently used first). Returns an empty list
    /// without creating the file if it does not exist yet.
    pub fn list(&self) -> io::Result<Vec<String>> {
        self.read_unlocked()
    }

    /// Moves `password` to index 0 (most recently used first), adding it if absent.
    /// Blank entries are ignored and return the current list unchanged.
    pub fn record_used(&self, password: &str) -> io::Result<Vec<String>> {
        let normalized = normalize_passwords([password]);
        let Some(entry) = normalized.into_iter().next() else {
            return self.list();
        };
        self.with_lock(|| {
            let mut current = self.read_unlocked()?;
            current.retain(|existing| existing != &entry);
            current.insert(0, entry);
            self.write_unlocked(&current)?;
            Ok(current)
        })
    }

    /// Appends any normalized passwords not already present, preserving the existing order.
    pub fn add_many(&self, passwords: &[String]) -> io::Result<Vec<String>> {
        let incoming = normalize_passwords(passwords);
        self.with_lock(|| {
            let mut current = self.read_unlocked()?;
            let mut changed = false;
            for candidate in incoming {
                if !current.contains(&candidate) {
                    current.push(candidate);
                    changed = true;
                }
            }
            if changed || (!self.path.exists() && !current.is_empty()) {
                self.write_unlocked(&current)?;
            }
            Ok(current)
        })
    }

    /// Replaces the entire list with normalized `passwords`.
    pub fn replace_all(&self, passwords: &[String]) -> io::Result<Vec<String>> {
        let normalized = normalize_passwords(passwords);
        self.with_lock(|| {
            self.write_unlocked(&normalized)?;
            Ok(normalized)
        })
    }

    /// Saves edits from a Settings text box without losing passwords added concurrently by another
    /// window since `base_snapshot` was loaded.
    ///
    /// Entries present on disk now that were absent from both `base_snapshot` and `edited` are
    /// prepended (keeping their order on disk), followed by the normalized `edited` entries.
    pub fn replace_preserving_concurrent(
        &self,
        base_snapshot: &[String],
        edited: &[String],
    ) -> io::Result<Vec<String>> {
        let base_normalized = normalize_passwords(base_snapshot);
        let edited_normalized = normalize_passwords(edited);
        self.with_lock(|| {
            let current = self.read_unlocked()?;
            let mut merged: Vec<String> = current
                .into_iter()
                .filter(|entry| {
                    !base_normalized.contains(entry) && !edited_normalized.contains(entry)
                })
                .collect();
            for entry in edited_normalized {
                if !merged.contains(&entry) {
                    merged.push(entry);
                }
            }
            self.write_unlocked(&merged)?;
            Ok(merged)
        })
    }

    fn read_unlocked(&self) -> io::Result<Vec<String>> {
        match fs::read_to_string(&self.path) {
            Ok(contents) => Ok(parse_file_contents(&contents)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    fn write_unlocked(&self, passwords: &[String]) -> io::Result<()> {
        let formatted = format_file_contents(passwords);
        write_atomically(&self.path, formatted.as_bytes())
    }

    fn lock_path(&self) -> PathBuf {
        let mut lock_name = self.path.file_name().unwrap_or_default().to_os_string();
        lock_name.push(".lock");
        self.path.with_file_name(lock_name)
    }

    fn with_lock<T>(&self, action: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        let lock_file = self.acquire_lock()?;
        let result = action();
        // Keep the .lock file on disk so competing processes always lock the same inode/file.
        drop(lock_file);
        result
    }

    fn acquire_lock(&self) -> io::Result<File> {
        let lock_path = self.lock_path();
        if let Some(parent) = lock_path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;
        file.lock()?;
        Ok(file)
    }
}

/// Strips only `\r`/`\n`, drops blank or whitespace-only entries, preserves leading/trailing spaces
/// verbatim, and removes exact duplicates while keeping the first occurrence.
pub fn normalize_passwords<I, S>(entries: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut kept: Vec<String> = Vec::new();
    for entry in entries {
        let cleaned = entry.as_ref().trim_matches(['\r', '\n']);
        if !cleaned.trim().is_empty() && !kept.iter().any(|existing| existing == cleaned) {
            kept.push(cleaned.to_owned());
        }
    }
    kept
}

/// Parses the plain-text passwords file. Strips a leading UTF-8 BOM if present and skips only line 1
/// when it begins with `HEADER_PREFIX` (so passwords starting with `#` are preserved verbatim).
pub fn parse_file_contents(contents: &str) -> Vec<String> {
    let without_bom = contents.strip_prefix('\u{FEFF}').unwrap_or(contents);
    let mut lines = without_bom.split('\n');
    let first_line = lines.next();
    let remaining: Vec<&str> = match first_line {
        Some(first) if first.trim_end_matches('\r').starts_with(HEADER_PREFIX) => lines.collect(),
        Some(first) => std::iter::once(first).chain(lines).collect(),
        None => Vec::new(),
    };
    normalize_passwords(remaining)
}

/// Formats passwords for disk storage with the archive-only header comment.
pub fn format_file_contents(passwords: &[String]) -> String {
    let normalized = normalize_passwords(passwords);
    let mut output = String::from(FILE_HEADER);
    output.push('\n');
    for password in normalized {
        output.push_str(&password);
        output.push('\n');
    }
    output
}

/// Parses lines pasted or typed into a Settings multiline password box (no header).
pub fn parse_box_lines(text: &str) -> Vec<String> {
    let without_bom = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    normalize_passwords(without_bom.split('\n'))
}

/// Formats passwords for display in a Settings multiline password box (no header).
pub fn format_box_lines(passwords: &[String]) -> String {
    normalize_passwords(passwords).join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::thread;

    #[test]
    fn missing_file_returns_empty_without_creating_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing").join(FILE_NAME);
        let store = PasswordStore::at(&path);

        assert_eq!(store.list().unwrap(), Vec::<String>::new());
        assert!(!path.exists());
    }

    #[test]
    fn round_trip_writes_header_and_omits_it_on_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let store = PasswordStore::at(&path);

        let saved = store
            .replace_all(&["alpha".to_owned(), "beta".to_owned()])
            .unwrap();
        assert_eq!(saved, vec!["alpha", "beta"]);

        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.starts_with(HEADER_PREFIX));
        assert_eq!(store.list().unwrap(), vec!["alpha", "beta"]);
    }

    #[test]
    fn passwords_starting_with_hash_and_utf8_bom_are_preserved() {
        let with_header =
            format!("\u{FEFF}{FILE_HEADER}\r\n#secret1\r\n# Hodoku Archive Passwords\r\n");
        assert_eq!(
            parse_file_contents(&with_header),
            vec!["#secret1", "# Hodoku Archive Passwords"]
        );

        let headerless = "\u{FEFF}#not-a-header\nplain\n";
        assert_eq!(
            parse_file_contents(headerless),
            vec!["#not-a-header", "plain"]
        );
    }

    #[test]
    fn spaces_are_preserved_blanks_dropped_and_duplicates_skipped() {
        let parsed = normalize_passwords([
            "  secret  \r\n",
            "secret",
            "",
            "   ",
            "\t\r\n",
            "a b",
            "  secret  ",
            "pass",
        ]);
        assert_eq!(parsed, vec!["  secret  ", "secret", "a b", "pass"]);

        let box_text = "  spaced  \r\n\n   \nsecond\n  spaced  ";
        assert_eq!(parse_box_lines(box_text), vec!["  spaced  ", "second"]);
        assert_eq!(
            format_box_lines(&["  spaced  ".to_owned(), "second".to_owned()]),
            "  spaced  \nsecond"
        );
    }

    #[test]
    fn record_used_places_password_first_and_moves_existing_entry() {
        let dir = tempfile::tempdir().unwrap();
        let store = PasswordStore::at(dir.path().join(FILE_NAME));

        assert_eq!(store.record_used("first").unwrap(), vec!["first"]);
        assert_eq!(
            store.record_used("second").unwrap(),
            vec!["second", "first"]
        );
        assert_eq!(
            store.record_used("third").unwrap(),
            vec!["third", "second", "first"]
        );
        assert_eq!(
            store.record_used("first").unwrap(),
            vec!["first", "third", "second"]
        );
        // Blank entry is ignored.
        assert_eq!(
            store.record_used("   ").unwrap(),
            vec!["first", "third", "second"]
        );
    }

    #[test]
    fn add_many_skips_duplicates_and_preserves_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = PasswordStore::at(dir.path().join(FILE_NAME));

        store
            .replace_all(&["one".to_owned(), "two".to_owned()])
            .unwrap();
        let updated = store
            .add_many(&[
                "two".to_owned(),
                "three".to_owned(),
                "  ".to_owned(),
                "four".to_owned(),
                "three".to_owned(),
            ])
            .unwrap();
        assert_eq!(updated, vec!["one", "two", "three", "four"]);
    }

    #[test]
    fn replace_preserving_concurrent_keeps_new_entries_and_applies_deletions() {
        let dir = tempfile::tempdir().unwrap();
        let store = PasswordStore::at(dir.path().join(FILE_NAME));

        let base = vec!["old1".to_owned(), "old2".to_owned()];
        store.replace_all(&base).unwrap();

        // Another window records "concurrent" while Settings is open.
        store.record_used("concurrent").unwrap();

        // Settings removes "old1" and adds "new1".
        let merged = store
            .replace_preserving_concurrent(&base, &["old2".to_owned(), "new1".to_owned()])
            .unwrap();
        assert_eq!(merged, vec!["concurrent", "old2", "new1"]);
        assert_eq!(store.list().unwrap(), vec!["concurrent", "old2", "new1"]);
    }

    #[test]
    fn concurrent_record_used_never_loses_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let store = Arc::new(PasswordStore::at(&path));

        let handles: Vec<_> = (0..8)
            .map(|thread_idx| {
                let store = Arc::clone(&store);
                thread::spawn(move || {
                    for item_idx in 0..25 {
                        store
                            .record_used(&format!("pw-{thread_idx}-{item_idx}"))
                            .unwrap();
                    }
                })
            })
            .collect();

        for handle in handles {
            handle.join().unwrap();
        }

        let final_list = store.list().unwrap();
        assert_eq!(final_list.len(), 200);
        for thread_idx in 0..8 {
            for item_idx in 0..25 {
                let expected = format!("pw-{thread_idx}-{item_idx}");
                assert!(
                    final_list.contains(&expected),
                    "missing password {expected}"
                );
            }
        }

        // Only the passwords file and its lock file remain (no leftover .tmp files).
        let mut names: Vec<String> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, vec![FILE_NAME, "archive-passwords.txt.lock"]);
    }
}
