//! RAM-only session password cache that never touches disk and zeroizes buffers on clear/drop.

use std::ptr;
use std::sync::Mutex;

/// Transient, process-local list of archive passwords tried first (most recently added first).
///
/// Entries are strictly kept in memory and volatile-zeroed when cleared or dropped so unsaved
/// passwords never sit on disk or linger unnecessarily in memory.
#[derive(Debug, Default)]
pub struct SessionPasswords {
    items: Mutex<Vec<String>>,
}

fn zeroize_string(mut text: String) {
    // SAFETY: `text` is exclusively owned here; we overwrite its backing UTF-8 bytes with zeros
    // using volatile writes so the compiler cannot optimize the wipe away before dropping.
    unsafe {
        let bytes = text.as_bytes_mut();
        for byte in bytes.iter_mut() {
            ptr::write_volatile(byte, 0);
        }
    }
    text.clear();
}

impl SessionPasswords {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts `password` at the front (moving it to the front if already present). Ignores empty strings.
    pub fn add(&self, password: &str) {
        if password.is_empty() {
            return;
        }
        let mut guard = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.retain(|existing| existing != password);
        guard.insert(0, password.to_owned());
    }

    /// Returns a cloned snapshot of session passwords (most recently added first).
    pub fn list(&self) -> Vec<String> {
        self.items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Returns `[session_passwords..., saved_passwords...]` deduplicated in priority order.
    pub fn combined_with(&self, saved: Vec<String>) -> Vec<String> {
        let mut combined = self.list();
        for pw in saved {
            if !combined.contains(&pw) {
                combined.push(pw);
            }
        }
        combined
    }

    /// Volatile-zeroes and clears every stored session password.
    pub fn clear_and_zeroize(&self) {
        let mut guard = self
            .items
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for item in guard.drain(..) {
            zeroize_string(item);
        }
    }
}

impl Drop for SessionPasswords {
    fn drop(&mut self) {
        self.clear_and_zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dedupes_moves_to_front_combines_and_zeroizes() {
        let store = SessionPasswords::new();
        store.add("");
        store.add("first");
        store.add("second");
        store.add("first");

        assert_eq!(store.list(), vec!["first", "second"]);
        assert_eq!(
            store.combined_with(vec!["second".to_owned(), "disk-pw".to_owned()]),
            vec!["first", "second", "disk-pw"]
        );

        store.clear_and_zeroize();
        assert!(store.list().is_empty());
    }
}
