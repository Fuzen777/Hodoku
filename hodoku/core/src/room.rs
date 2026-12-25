//! Free disk space checks so an extraction that won't fit fails clearly before writing.

use std::path::{Component, Path, Prefix};

/// Kept free beyond the archive's unpacked size (100 MB + 5%).
const MARGIN_BYTES: u64 = 100 * 1024 * 1024;
const MARGIN_PERCENT: u64 = 5;

/// A drive and the bytes available on it to the current user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveSpace {
    /// Human-readable drive label (`"D:"`, or `r"\\server\share"` for network shares).
    pub drive: String,
    pub free: u64,
}

/// Reports available disk space for a destination folder. Tests supply a fake.
pub trait DiskSpace: Send + Sync {
    /// Returns free space for `folder` (which may not exist yet), or `None` if unavailable.
    fn free(&self, folder: &Path) -> Option<DriveSpace>;
}

/// Queries the operating system for available disk space.
pub struct SystemDisks;

impl DiskSpace for SystemDisks {
    fn free(&self, folder: &Path) -> Option<DriveSpace> {
        let existing = folder.ancestors().find(|path| path.is_dir())?;
        Some(DriveSpace {
            drive: drive_name(folder),
            free: free_bytes(existing)?,
        })
    }
}

#[cfg(windows)]
fn free_bytes(folder: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = folder
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut available = 0_u64;
    // SAFETY: `wide` is NUL-terminated UTF-16 and outlives the call; `available` is a valid out-pointer.
    let succeeded = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (succeeded != 0).then_some(available)
}

#[cfg(not(windows))]
fn free_bytes(_folder: &Path) -> Option<u64> {
    None
}

/// Human-readable drive name for `folder`: `"D:"` or `r"\\server\share"`.
pub fn drive_name(folder: &Path) -> String {
    match folder.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                format!("{}:", char::from(letter).to_ascii_uppercase())
            }
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
                r"\\{}\{}",
                server.to_string_lossy(),
                share.to_string_lossy()
            ),
            _ => prefix.as_os_str().to_string_lossy().into_owned(),
        },
        _ => folder.display().to_string(),
    }
}

/// Details when a drive lacks enough room for an extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortfall {
    pub drive: String,
    pub free: u64,
    pub needed: u64,
}

/// Checks whether `bytes` fits on `space` including the safety margin; returns `None` when it fits.
pub fn shortfall(space: &DriveSpace, bytes: u64) -> Option<Shortfall> {
    let needed = bytes
        .saturating_add(MARGIN_BYTES)
        .saturating_add(bytes / 100 * MARGIN_PERCENT);
    (space.free < needed).then(|| Shortfall {
        drive: space.drive.clone(),
        free: space.free,
        needed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    #[test]
    fn checks_margin_before_allowing_unpack() {
        let space = |free_mb: u64| DriveSpace {
            drive: "D:".to_owned(),
            free: free_mb * MB,
        };
        assert_eq!(shortfall(&space(2000), 1000 * MB), None);
        assert_eq!(
            shortfall(&space(1100), 1000 * MB),
            Some(Shortfall {
                drive: "D:".to_owned(),
                free: 1100 * MB,
                needed: 1000 * MB + 100 * MB + 50 * MB,
            })
        );
    }

    #[test]
    fn formats_drive_names() {
        assert_eq!(drive_name(Path::new(r"d:\Downloads\Album.zip")), "D:");
        assert_eq!(drive_name(Path::new(r"\\?\D:\Downloads")), "D:");
        assert_eq!(
            drive_name(Path::new(r"\\nas\media\Archives")),
            r"\\nas\media"
        );
    }

    #[cfg(windows)]
    #[test]
    fn queries_existing_ancestor_for_missing_folder() {
        let dir = tempfile::tempdir().unwrap();
        let space = SystemDisks
            .free(&dir.path().join("does-not-exist").join("nested"))
            .unwrap();
        assert!(space.free > 0);
        assert_eq!(space.drive, drive_name(dir.path()));
    }
}
