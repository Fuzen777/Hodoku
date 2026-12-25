//! Replacing a file's contents without ever leaving it half-written.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

/// Tells apart the temporary files of writes happening at once.
static WRITES: AtomicU64 = AtomicU64::new(0);

/// Number of rename attempts on transient Windows sharing/AV locks.
const RENAME_ATTEMPTS: usize = 10;
const RENAME_BACKOFF: Duration = Duration::from_millis(15);

/// Writes `contents` to a unique temporary file beside `path`, syncs it, then renames it over `path`
/// so a crash mid-write leaves the previous file intact. Creates parent folders if needed.
pub fn write_atomically(path: &Path, contents: &[u8]) -> io::Result<()> {
    let folder = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the path has no folder"))?;
    fs::create_dir_all(folder)?;

    let mut temporary_name = path.file_name().unwrap_or_default().to_os_string();
    temporary_name.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        WRITES.fetch_add(1, Ordering::Relaxed)
    ));
    let temporary_path = folder.join(temporary_name);

    let written = File::create(&temporary_path).and_then(|mut file| {
        file.write_all(contents)?;
        file.sync_all()
    });
    let result = written.and_then(|()| rename_with_retry(&temporary_path, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary_path);
    }
    result
}

fn rename_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    for attempt in 1..=RENAME_ATTEMPTS {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < RENAME_ATTEMPTS && is_transient_lock_error(&error) => {
                thread::sleep(RENAME_BACKOFF);
            }
            Err(error) => return Err(error),
        }
    }
    unreachable!("loop always returns on the final attempt")
}

fn is_transient_lock_error(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied || matches!(error.raw_os_error(), Some(5 | 32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_the_file_and_leaves_no_temporary_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("nested").join("file.txt");

        write_atomically(&path, b"first").unwrap();
        write_atomically(&path, b"second").unwrap();

        assert_eq!(fs::read(&path).unwrap(), b"second");
        let names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, ["file.txt"]);
    }

    #[test]
    fn writes_of_the_same_file_at_once_all_succeed() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("same.txt");
        let writers: Vec<_> = (0..8u8)
            .map(|writer| {
                let path = path.clone();
                std::thread::spawn(move || {
                    (0..20).all(|_| write_atomically(&path, &[writer; 64]).is_ok())
                })
            })
            .collect();
        for writer in writers {
            assert!(writer.join().unwrap(), "every write succeeded");
        }
        let kept = fs::read(&path).unwrap();
        assert!(
            kept.len() == 64 && kept.iter().all(|byte| *byte == kept[0]),
            "one writer's contents remained intact"
        );
        assert_eq!(
            fs::read_dir(folder.path()).unwrap().count(),
            1,
            "no temporary file left behind"
        );
    }
}
