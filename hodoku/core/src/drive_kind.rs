//! Windows SSD vs HDD detection via `IOCTL_STORAGE_QUERY_PROPERTY` (`StorageDeviceSeekPenaltyProperty`)
//! without requiring administrator privileges.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use crate::room::drive_name;

/// Physical backing media class used to choose safe per-drive extraction concurrency.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    /// Solid-state storage (NVMe / SATA SSD) — no mechanical seek penalty.
    Ssd,
    /// Spinning mechanical hard drive — concurrent writes hurt throughput badly.
    Hdd,
    /// Network share, virtual volume, or unreadable device metadata.
    Unknown,
}

impl DriveKind {
    /// Recommended automatic concurrent extraction count for this drive class.
    pub fn default_concurrency(self) -> usize {
        match self {
            Self::Ssd => 2,
            Self::Hdd | Self::Unknown => 1,
        }
    }

    /// Whether intra-ZIP parallel large-entry extraction (`HODO-011`) should be enabled.
    pub fn allow_parallel_zip(self) -> bool {
        !matches!(self, Self::Hdd)
    }
}

/// Abstracts drive-kind detection so queue scheduling can be deterministically unit-tested.
pub trait DriveDetector: Send + Sync {
    fn detect(&self, folder: &Path) -> DriveKind;
}

/// Cached OS-backed drive detector querying Windows seek-penalty descriptors once per drive letter.
#[derive(Default)]
pub struct SystemDriveDetector {
    cache: Mutex<HashMap<String, DriveKind>>,
}

impl DriveDetector for SystemDriveDetector {
    fn detect(&self, folder: &Path) -> DriveKind {
        let drive = drive_name(folder);
        if let Some(&cached) = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&drive)
        {
            return cached;
        }
        let detected = query_drive_kind(&drive);
        self.cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(drive, detected);
        detected
    }
}

#[cfg(windows)]
fn query_drive_kind(drive: &str) -> DriveKind {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
        STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty,
    };

    let bytes = drive.as_bytes();
    if bytes.len() != 2 || bytes[1] != b':' || !bytes[0].is_ascii_alphabetic() {
        return DriveKind::Unknown;
    }
    let device_path = format!(r"\\.\{}", drive);
    let wide: Vec<u16> = std::ffi::OsStr::new(&device_path)
        .encode_wide()
        .chain([0])
        .collect();

    // SAFETY: opening a volume handle with `dwDesiredAccess = 0` performs metadata queries only
    // and requires no administrator privileges.
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return DriveKind::Unknown;
    }

    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut descriptor = DEVICE_SEEK_PENALTY_DESCRIPTOR {
        Version: 0,
        Size: 0,
        IncursSeekPenalty: false,
    };
    let mut returned = 0_u32;

    // SAFETY: input and output structs are valid stack allocations matching their byte sizes;
    // handle is closed immediately after the call.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast::<c_void>(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            (&raw mut descriptor).cast::<c_void>(),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            &mut returned,
            ptr::null_mut(),
        )
    };
    // SAFETY: `handle` is valid and closed once.
    unsafe { CloseHandle(handle) };

    if ok == 0 || (returned as usize) < size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() {
        DriveKind::Unknown
    } else if descriptor.IncursSeekPenalty {
        DriveKind::Hdd
    } else {
        DriveKind::Ssd
    }
}

#[cfg(not(windows))]
fn query_drive_kind(_drive: &str) -> DriveKind {
    DriveKind::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_concurrency_and_parallel_zip_flags_match_drive_kind() {
        assert_eq!(DriveKind::Ssd.default_concurrency(), 2);
        assert!(DriveKind::Ssd.allow_parallel_zip());

        assert_eq!(DriveKind::Hdd.default_concurrency(), 1);
        assert!(!DriveKind::Hdd.allow_parallel_zip());

        assert_eq!(DriveKind::Unknown.default_concurrency(), 1);
        assert!(DriveKind::Unknown.allow_parallel_zip());
    }

    #[cfg(windows)]
    #[test]
    fn queries_local_drives_without_admin() {
        let detector = SystemDriveDetector::default();
        let d_kind = detector.detect(Path::new(r"D:\"));
        let f_kind = detector.detect(Path::new(r"F:\"));
        let unc_kind = detector.detect(Path::new(r"\\server\share\dir"));
        assert_eq!(unc_kind, DriveKind::Unknown);
        eprintln!("Detected drives: D:={d_kind:?}, F:={f_kind:?}");
    }
}
