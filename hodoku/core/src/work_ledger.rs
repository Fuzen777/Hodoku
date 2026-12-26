//! Atomic ledger tracking active temporary extraction and browse staging folders so leftover
//! directories from forced exits or crashes are silently swept on the next launch.

use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::atomic_file::write_atomically;

/// Filename stored inside Hodoku's data folder.
pub const LEDGER_FILENAME: &str = "active-work-folders.json";

const REMOVE_ATTEMPTS: usize = 6;
const REMOVE_RETRY_DELAY: Duration = Duration::from_millis(50);

/// One tracked temporary directory paired with its owning process ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkFolderEntry {
    pub path: PathBuf,
    pub pid: u32,
}

/// Counts produced by [`WorkLedger::sweep_stale`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    pub removed: usize,
    pub pruned_missing: usize,
    pub kept_live: usize,
    pub kept_offline: usize,
    pub kept_failed: usize,
}

/// Thread-safe, atomically persisted ledger of active Hodoku temporary folders.
pub struct WorkLedger {
    path: PathBuf,
    lock: Mutex<()>,
}

impl WorkLedger {
    pub fn open(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Records `work_dir` as owned by `pid` before creating or populating it.
    pub fn record(&self, work_dir: &Path, pid: u32) -> io::Result<()> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut entries = read_entries(&self.path);
        let key = normalize_key(work_dir);
        entries.retain(|entry| normalize_key(&entry.path) != key);
        entries.push(WorkFolderEntry {
            path: work_dir.to_path_buf(),
            pid,
        });
        write_entries(&self.path, &entries)
    }

    /// Removes `work_dir` from the ledger once deleted.
    pub fn remove(&self, work_dir: &Path) -> io::Result<()> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut entries = read_entries(&self.path);
        let key = normalize_key(work_dir);
        let before = entries.len();
        entries.retain(|entry| normalize_key(&entry.path) != key);
        if entries.len() != before {
            write_entries(&self.path, &entries)?;
        }
        Ok(())
    }

    /// Returns a snapshot of currently tracked entries.
    pub fn entries(&self) -> Vec<WorkFolderEntry> {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        read_entries(&self.path)
    }

    /// Deletes leftover folders owned by exited processes, keeping entries for live processes and
    /// currently offline/unplugged drives.
    pub fn sweep_stale(&self) -> SweepReport {
        self.sweep_stale_with(is_process_alive, is_drive_ready)
    }

    pub fn sweep_stale_with(
        &self,
        is_pid_alive: impl Fn(u32) -> bool,
        is_drive_ready: impl Fn(&Path) -> bool,
    ) -> SweepReport {
        let _guard = self
            .lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let original = read_entries(&self.path);
        if original.is_empty() {
            return SweepReport::default();
        }
        let current_pid = std::process::id();
        let mut kept = Vec::with_capacity(original.len());
        let mut report = SweepReport::default();

        for entry in &original {
            if !is_safe_hodoku_work_dir(&entry.path) {
                continue;
            }
            if entry.pid == current_pid || is_pid_alive(entry.pid) {
                kept.push(entry.clone());
                report.kept_live += 1;
                continue;
            }
            if !is_drive_ready(&entry.path) {
                kept.push(entry.clone());
                report.kept_offline += 1;
                continue;
            }
            if !entry.path.exists() {
                report.pruned_missing += 1;
                continue;
            }
            let _ = remove_dir_all_retrying(&entry.path);
            if !entry.path.exists() {
                report.removed += 1;
            } else {
                kept.push(entry.clone());
                report.kept_failed += 1;
            }
        }

        if kept != original {
            let _ = write_entries(&self.path, &kept);
        }
        report
    }
}

/// Guards against corrupt ledger entries ever causing deletion of an unrelated directory.
pub fn is_safe_hodoku_work_dir(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.starts_with(".hodoku-work-")
        || lower.starts_with(".hodoku-tar-")
        || lower.starts_with("hodoku-view-")
        || lower.starts_with("hodoku-list-tar-")
}

/// Removes `path` recursively, retrying briefly so Windows can release recently closed child handles.
pub fn remove_dir_all_retrying(path: &Path) -> io::Result<()> {
    let mut last_err = None;
    for attempt in 0..REMOVE_ATTEMPTS {
        if !path.exists() {
            return Ok(());
        }
        match fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                last_err = Some(err);
                if attempt + 1 < REMOVE_ATTEMPTS {
                    thread::sleep(REMOVE_RETRY_DELAY);
                }
            }
        }
    }
    if !path.exists() {
        return Ok(());
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("couldn't remove temporary folder")))
}

/// Returns `false` when the path's drive root or share prefix cannot currently be reached.
pub fn is_drive_ready(path: &Path) -> bool {
    let mut components = path.components();
    if let Some(Component::Prefix(prefix)) = components.next() {
        let mut root = PathBuf::from(prefix.as_os_str());
        if let Some(Component::RootDir) = components.next() {
            root.push(Component::RootDir.as_os_str());
        }
        return fs::metadata(&root).is_ok();
    }
    true
}

/// Returns `true` when `pid` is currently running.
#[cfg(windows)]
pub fn is_process_alive(pid: u32) -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    const STILL_ACTIVE: u32 = 259;

    if pid == 0 {
        return false;
    }
    if pid == std::process::id() {
        return true;
    }
    // SAFETY: plain Win32 query call with no borrowed pointers.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        // SAFETY: reads thread-local last error set by OpenProcess above.
        return unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
    }
    // SAFETY: `handle` is freshly returned by OpenProcess and closed once on drop.
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut exit_code = 0_u32;
    // SAFETY: `handle` is valid and `exit_code` is writable stack memory.
    let ok = unsafe { GetExitCodeProcess(handle.as_raw_handle(), &mut exit_code) };
    ok != 0 && exit_code == STILL_ACTIVE
}

#[cfg(not(windows))]
pub fn is_process_alive(pid: u32) -> bool {
    pid == std::process::id()
}

fn read_entries(path: &Path) -> Vec<WorkFolderEntry> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str::<Vec<WorkFolderEntry>>(&text).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

fn write_entries(path: &Path, entries: &[WorkFolderEntry]) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(entries)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    write_atomically(path, &bytes)
}

fn normalize_key(path: &Path) -> String {
    let text = path.display().to_string();
    text.strip_prefix(r"\\?\")
        .unwrap_or(&text)
        .replace('/', r"\")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_deduplicates_and_removes_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = WorkLedger::open(dir.path().join(LEDGER_FILENAME));
        let work_a = dir.path().join(".hodoku-work-1-0");
        let work_b = dir.path().join("hodoku-view-1");

        ledger.record(&work_a, 100).unwrap();
        ledger.record(&work_a, 200).unwrap();
        ledger.record(&work_b, 200).unwrap();

        let entries = ledger.entries();
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().any(|e| e.path == work_a && e.pid == 200));
        assert!(entries.iter().any(|e| e.path == work_b && e.pid == 200));

        ledger.remove(&work_a).unwrap();
        assert_eq!(
            ledger.entries(),
            vec![WorkFolderEntry {
                path: work_b,
                pid: 200
            }]
        );
    }

    #[test]
    fn sweep_removes_dead_preserves_live_offline_and_non_hodoku() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = WorkLedger::open(dir.path().join(LEDGER_FILENAME));

        let dead_work = dir.path().join(".hodoku-work-999-0");
        let dead_tar = dir.path().join(".hodoku-tar-999-0");
        let dead_view = dir.path().join("hodoku-view-999");
        let live_work = dir.path().join(".hodoku-work-888-0");
        let offline_work = dir.path().join(".hodoku-work-777-0");
        let missing_work = dir.path().join(".hodoku-work-666-0");
        let unrelated = dir.path().join("important-user-folder");

        for folder in [
            &dead_work,
            &dead_tar,
            &dead_view,
            &live_work,
            &offline_work,
            &unrelated,
        ] {
            fs::create_dir_all(folder).unwrap();
            fs::write(folder.join("partial.bin"), b"data").unwrap();
        }

        ledger.record(&dead_work, 999).unwrap();
        ledger.record(&dead_tar, 999).unwrap();
        ledger.record(&dead_view, 999).unwrap();
        ledger.record(&live_work, 888).unwrap();
        ledger.record(&offline_work, 777).unwrap();
        ledger.record(&missing_work, 666).unwrap();
        ledger.record(&unrelated, 999).unwrap();

        let report =
            ledger.sweep_stale_with(|pid| pid == 888, |path| path != offline_work.as_path());

        assert_eq!(report.removed, 3);
        assert_eq!(report.pruned_missing, 1);
        assert_eq!(report.kept_live, 1);
        assert_eq!(report.kept_offline, 1);
        assert_eq!(report.kept_failed, 0);

        assert!(!dead_work.exists());
        assert!(!dead_tar.exists());
        assert!(!dead_view.exists());
        assert!(live_work.exists());
        assert!(offline_work.exists());
        assert!(unrelated.exists());

        let remaining = ledger.entries();
        assert_eq!(remaining.len(), 2);
        assert!(remaining.iter().any(|e| e.path == live_work));
        assert!(remaining.iter().any(|e| e.path == offline_work));
    }

    #[cfg(windows)]
    #[test]
    fn is_process_alive_detects_current_and_exited_child() {
        assert!(!is_process_alive(0));
        assert!(is_process_alive(std::process::id()));

        let mut child = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "exit 0"])
            .spawn()
            .unwrap();
        let pid = child.id();
        let status = child.wait().unwrap();
        assert!(status.success());
        assert!(!is_process_alive(pid));
    }
}
