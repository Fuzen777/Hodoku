//! UI-free archive browsing helpers: session temp folder lifecycle, archive inspection with
//! optional `.tar.*` caching, virtual-folder selection expansion, and single-entry extraction for
//! opening files with their default app.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::pause::PauseToken;
use crate::room::DiskSpace;
use crate::unpack::{
    self, ArchiveEntry, ArchiveSet, Completeness, Failure, Format, Listing, UnpackProblem,
    WorkDirGuard, clutter, files, rar, sevenz_cli, zips,
};
use crate::work_ledger::WorkLedger;

/// Preview regular entries only. Never hand a file to its associated program.
pub fn preview_entry(
    set: &ArchiveSet,
    entry: &ArchiveEntry,
    cached_tar: Option<&Path>,
    passwords: &[String],
    text: bool,
) -> Result<(Vec<u8>, Option<String>), UnpackProblem> {
    let limit = if text { 1024 * 1024 } else { 48 * 1024 * 1024 };
    if entry.is_dir
        || entry.is_symlink
        || files::safe_relative(&entry.path).is_none()
        || (!text && entry.size > limit)
    {
        return Err(UnpackProblem::Unsupported {
            detail: "file is unsafe or too large to preview".into(),
        });
    }
    let source = cached_tar
        .or_else(|| set.first())
        .ok_or_else(|| UnpackProblem::MissingPart {
            part: set.part_name(1),
        })?;
    let candidates = (!entry.encrypted)
        .then_some(None)
        .into_iter()
        .chain(passwords.iter().map(|p| Some(p.as_str())));
    for password in candidates {
        let result = if set.format == Format::Zip {
            zips::read_bounded(&set.leading_parts(), entry.index, password, limit, text)
        } else {
            sevenz_cli::preview(source, &entry.path, password, limit)
        };
        match result {
            Ok(data) if data.len() as u64 == entry.size.min(limit) => {
                return Ok((data, password.map(str::to_owned)));
            }
            Ok(_) => {
                return Err(UnpackProblem::Damaged {
                    detail: "unexpected preview length".into(),
                });
            }
            Err(Failure::WrongPassword | Failure::NeedsPassword) => continue,
            Err(other) => return Err(unpack::problem(other)),
        }
    }
    Err(UnpackProblem::NeedsPassword)
}

/// Sidebar location category in the Explorer-style Browse page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FsPlaceKind {
    QuickAccess,
    Drive,
}

/// A quick-access folder or mounted drive displayed in the Browse sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsPlace {
    pub label: String,
    pub path: String,
    pub kind: FsPlaceKind,
}

/// Entry kind returned by filtered Windows directory listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FsEntryKind {
    Folder,
    Archive,
}

/// A visible folder or supported archive (with split parts collapsed into one row).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    pub kind: FsEntryKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    pub parts_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_ms: Option<i64>,
}

/// Filtered directory contents showing only subdirectories and supported archives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryListing {
    pub path: String,
    pub parent: Option<String>,
    pub entries: Vec<FsEntry>,
}

const IGNORED_SYSTEM_FOLDERS: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "$sysreset",
    "recovery",
    "config.msi",
    "msocache",
];

fn is_ignored_folder(name: &str, path: &Path) -> bool {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with(".hodoku-work-")
        || lower.starts_with(".hodoku-tar-")
        || IGNORED_SYSTEM_FOLDERS.iter().any(|&skip| skip == lower)
    {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_SYSTEM;
        if let Ok(meta) = fs::metadata(path)
            && (meta.file_attributes() & FILE_ATTRIBUTE_SYSTEM) != 0
        {
            return true;
        }
    }
    #[cfg(not(windows))]
    let _ = path;
    false
}

/// Lists quick-access user folders (`Desktop`, `Downloads`, `Documents`) and mounted drives.
pub fn list_places() -> Vec<FsPlace> {
    let mut places = Vec::new();
    if let Some(home) = dirs::home_dir() {
        for name in ["Desktop", "Downloads", "Documents"] {
            let candidate = home.join(name);
            if candidate.is_dir() {
                places.push(FsPlace {
                    label: name.to_owned(),
                    path: candidate.display().to_string(),
                    kind: FsPlaceKind::QuickAccess,
                });
            }
        }
    }
    places.extend(list_drives());
    places
}

#[cfg(windows)]
fn list_drives() -> Vec<FsPlace> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetLogicalDrives, GetVolumeInformationW};

    // SAFETY: `GetLogicalDrives` takes no arguments and returns a bitmask of drives A..Z.
    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();
    for idx in 0..26_u32 {
        if (mask & (1_u32 << idx)) == 0 {
            continue;
        }
        let letter = (b'A' + idx as u8) as char;
        let root = format!(r"{letter}:\");
        let wide_root: Vec<u16> = std::ffi::OsStr::new(&root)
            .encode_wide()
            .chain([0])
            .collect();
        let mut vol_name = [0_u16; 261];
        // SAFETY: buffers are valid stack arrays sized to `vol_name.len()`.
        let ok = unsafe {
            GetVolumeInformationW(
                wide_root.as_ptr(),
                vol_name.as_mut_ptr(),
                vol_name.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        let label = if ok != 0 {
            let end = vol_name
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(vol_name.len());
            let name = String::from_utf16_lossy(&vol_name[..end]);
            let trimmed = name.trim();
            if trimmed.is_empty() {
                format!("Local Disk ({letter}:)")
            } else {
                format!("{trimmed} ({letter}:)")
            }
        } else {
            format!("Local Disk ({letter}:)")
        };
        drives.push(FsPlace {
            label,
            path: root,
            kind: FsPlaceKind::Drive,
        });
    }
    drives
}

#[cfg(not(windows))]
fn list_drives() -> Vec<FsPlace> {
    Vec::new()
}

/// Lists subdirectories and supported archive sets inside `dir`, hiding non-archive files and
/// Windows system folders. Split archives are collapsed into a single entry.
pub fn list_directory_filtered(dir: &Path) -> Result<DirectoryListing, String> {
    let canonical = if dir.as_os_str().is_empty() {
        return Err("Folder path is empty.".to_owned());
    } else {
        dir.to_path_buf()
    };
    let reader = fs::read_dir(&canonical).map_err(|err| format!("Couldn't read folder: {err}"))?;

    let mut folders = Vec::new();
    let mut archive_paths = Vec::new();

    for item in reader.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let Ok(file_type) = item.file_type() else {
            continue;
        };
        let is_dir = file_type.is_dir() || (file_type.is_symlink() && path.is_dir());
        if is_dir {
            if is_ignored_folder(&name, &path) {
                continue;
            }
            let modified_ms = fs::metadata(&path)
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(files::system_time_to_ms);
            folders.push(FsEntry {
                name,
                path: path.display().to_string(),
                kind: FsEntryKind::Folder,
                format: None,
                parts_count: 0,
                size_bytes: None,
                modified_ms,
            });
        } else if unpack::is_supported_archive_path(&path) {
            archive_paths.push(path);
        }
    }

    let mut archives = Vec::new();
    for set in unpack::sets_among(&archive_paths) {
        let first = primary_archive_path(&set);
        let size_bytes: u64 = set
            .parts()
            .map(|part| fs::metadata(part).map_or(0, |meta| meta.len()))
            .sum();
        let modified_ms = fs::metadata(&first)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(files::system_time_to_ms);
        archives.push(FsEntry {
            name: set.name(),
            path: first.display().to_string(),
            kind: FsEntryKind::Archive,
            format: Some(set.format.label().to_owned()),
            parts_count: set.parts().count(),
            size_bytes: Some(size_bytes),
            modified_ms,
        });
    }

    folders.sort_by_key(|entry| entry.name.to_lowercase());
    archives.sort_by_key(|entry| entry.name.to_lowercase());
    folders.extend(archives);

    let parent = canonical
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.display().to_string());

    Ok(DirectoryListing {
        path: canonical.display().to_string(),
        parent,
        entries: folders,
    })
}

/// Manages the per-process temporary directory holding files opened from the Archive Browser
/// and cached inner `.tar` streams for compressed tarballs. Cleaned up on exit and optionally
/// tracked in [`WorkLedger`] for next-startup crash sweeps.
#[derive(Clone)]
pub struct ViewTempSession {
    root: PathBuf,
    ledger: Option<Arc<WorkLedger>>,
    tracked: Arc<AtomicBool>,
}

impl ViewTempSession {
    pub fn new() -> Self {
        Self {
            root: std::env::temp_dir().join(format!("hodoku-view-{}", std::process::id())),
            ledger: None,
            tracked: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn new_with_ledger(ledger: Arc<WorkLedger>) -> Self {
        Self {
            root: std::env::temp_dir().join(format!("hodoku-view-{}", std::process::id())),
            ledger: Some(ledger),
            tracked: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn at(root: PathBuf) -> Self {
        Self {
            root,
            ledger: None,
            tracked: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn ensure_tracked(&self) {
        if let Some(ledger) = &self.ledger
            && !self.tracked.swap(true, Ordering::Relaxed)
        {
            let _ = ledger.record(&self.root, std::process::id());
        }
    }

    pub fn tar_cache_dir(&self) -> PathBuf {
        self.ensure_tracked();
        self.root.join("tar-cache")
    }

    pub fn files_dir(&self) -> PathBuf {
        self.ensure_tracked();
        self.root.join("files")
    }

    pub fn cleanup(&self) {
        let _ = crate::work_ledger::remove_dir_all_retrying(&self.root);
        if !self.root.exists()
            && let Some(ledger) = &self.ledger
        {
            let _ = ledger.remove(&self.root);
            self.tracked.store(false, Ordering::Relaxed);
        }
    }
}

impl Default for ViewTempSession {
    fn default() -> Self {
        Self::new()
    }
}

/// Metadata and normalized entries returned when an archive opens in the Archive Browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BrowseArchiveInfo {
    pub archive_path: String,
    pub name: String,
    pub stem: String,
    pub format: String,
    pub folder: String,
    pub parts_count: usize,
    pub size_bytes: u64,
    pub has_encrypted: bool,
    pub unlocked: bool,
    pub total_files: u64,
    pub total_bytes: u64,
    pub entries: Vec<ArchiveEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_part: Option<String>,
}

/// Result of inspecting an archive for browsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InspectOutcome {
    Opened {
        info: BrowseArchiveInfo,
        used_password: Option<String>,
        cached_inner_tar: Option<PathBuf>,
    },
    Locked {
        archive_path: String,
        name: String,
        format: String,
        folder: String,
        parts_count: usize,
        size_bytes: u64,
        tried: u32,
    },
}

/// Deduplicated archive entries expanded from a user's selected files/folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedSelection {
    pub entry_indices: Vec<u32>,
    pub entry_paths: Vec<String>,
    pub file_count: u64,
    pub total_bytes: u64,
}

/// Result of extracting a single entry into the managed temp folder for opening.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenEntryResult {
    pub path: PathBuf,
    pub used_password: Option<String>,
    pub password_index: Option<usize>,
}

/// Normalizes an archive entry path to forward slashes without leading `/` or `./`, or trailing `/`.
pub fn normalize_entry_path(raw: &str) -> String {
    raw.replace('\\', "/")
        .split('/')
        .filter(|segment| !segment.is_empty() && *segment != ".")
        .collect::<Vec<_>>()
        .join("/")
}

/// Computes a deterministic 64-bit FNV-1a cache key from the archive's path, total size, and mtime.
fn archive_cache_key(set: &ArchiveSet) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    let feed = |hash: &mut u64, bytes: &[u8]| {
        for &byte in bytes {
            *hash ^= u64::from(byte);
            *hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    if let Some(first) = set.first() {
        feed(&mut hash, first.to_string_lossy().to_lowercase().as_bytes());
        if let Ok(meta) = fs::metadata(first)
            && let Ok(modified) = meta.modified()
            && let Ok(since_epoch) = modified.duration_since(UNIX_EPOCH)
        {
            feed(&mut hash, &since_epoch.as_nanos().to_le_bytes());
        }
    }
    let total_size: u64 = set
        .parts()
        .map(|part| fs::metadata(part).map_or(0, |meta| meta.len()))
        .sum();
    feed(&mut hash, &total_size.to_le_bytes());
    format!("{hash:016x}")
}

fn primary_archive_path(set: &ArchiveSet) -> PathBuf {
    set.first().map(Path::to_path_buf).unwrap_or_else(|| {
        set.parts()
            .next()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| set.folder().join(set.name()))
    })
}

fn clean_entries(raw: Vec<ArchiveEntry>) -> (Vec<ArchiveEntry>, u64, u64) {
    let mut entries = Vec::with_capacity(raw.len());
    let mut total_files = 0_u64;
    let mut total_bytes = 0_u64;
    for mut entry in raw {
        if clutter::is_clutter(&entry.path) {
            continue;
        }
        let normalized = normalize_entry_path(&entry.path);
        if normalized.is_empty() {
            continue;
        }
        entry.path = normalized;
        if !entry.is_dir && !entry.is_symlink {
            total_files = total_files.saturating_add(1);
            total_bytes = total_bytes.saturating_add(entry.size);
        }
        entries.push(entry);
    }
    (entries, total_files, total_bytes)
}

/// Inspects an archive for browsing. Visible-header encrypted archives open immediately (with
/// `unlocked: false`) so the user can browse filenames and only enter a password when opening or
/// extracting a file. Hidden-header encrypted RAR/7z archives try `passwords` and return
/// `InspectOutcome::Locked` if none unlock the header.
pub fn inspect_archive(
    set: &ArchiveSet,
    passwords: &[String],
    tar_cache_dir: &Path,
    seven_zip_path: Option<&Path>,
    cancel: &CancelToken,
) -> Result<InspectOutcome, UnpackProblem> {
    let known_missing_part = match set.completeness() {
        Completeness::Complete => None,
        Completeness::Missing(part) => {
            if set.first().is_none() {
                return Err(UnpackProblem::MissingPart { part });
            }
            Some(part)
        }
        Completeness::Unsupported(detail) => return Err(UnpackProblem::Unsupported { detail }),
    };
    let first = set.first().ok_or_else(|| UnpackProblem::MissingPart {
        part: set.part_name(1),
    })?;
    let leading = set.leading_parts();
    let archive_path = primary_archive_path(set).display().to_string();
    let name = set.name();
    let stem = set.stem.clone();
    let format = set.format.label().to_owned();
    let folder = set.folder().display().to_string();
    let parts_count = set.parts().count();
    let size_bytes: u64 = set
        .parts()
        .map(|part| fs::metadata(part).map_or(0, |meta| meta.len()))
        .sum();

    let locked = |tried: u32| InspectOutcome::Locked {
        archive_path: archive_path.clone(),
        name: name.clone(),
        format: format.clone(),
        folder: folder.clone(),
        parts_count,
        size_bytes,
        tried,
    };

    let (raw_entries, has_encrypted, used_password, cached_inner_tar, missing_part) = match set
        .format
    {
        Format::Zip => match zips::list_entries_raw(&leading) {
            Ok((entries, has_encrypted)) => {
                (entries, has_encrypted, None, None, known_missing_part)
            }
            Err(failure) => {
                if let Some(part) = known_missing_part {
                    return Err(UnpackProblem::MissingPart { part });
                }
                return Err(unpack::problem(failure));
            }
        },
        Format::Rar => match rar::list_entries_partial(first, None) {
            Ok(partial) => (
                partial.entries,
                partial.has_encrypted,
                None,
                None,
                partial.missing_part.or(known_missing_part),
            ),
            Err(Failure::NeedsPassword) => {
                let mut tried = 0_u32;
                let mut found = None;
                for pw in passwords {
                    match rar::list_entries_partial(first, Some(pw)) {
                        Ok(partial) => {
                            found = Some((
                                partial.entries,
                                partial.has_encrypted,
                                Some(pw.clone()),
                                partial.missing_part.or_else(|| known_missing_part.clone()),
                            ));
                            break;
                        }
                        Err(
                            Failure::NeedsPassword | Failure::WrongPassword | Failure::Damaged(_),
                        ) => {
                            tried += 1;
                        }
                        Err(failure) => return Err(unpack::problem(failure)),
                    }
                }
                let Some((entries, has_encrypted, pw, missing)) = found else {
                    return Ok(locked(tried));
                };
                (entries, has_encrypted, pw, None, missing)
            }
            Err(failure) => return Err(unpack::problem(failure)),
        },
        Format::SevenZip => {
            match sevenz_cli::list_entries_partial(
                first,
                None,
                seven_zip_path,
                cancel,
                known_missing_part.as_deref(),
            ) {
                Ok((entries, has_encrypted, missing)) => {
                    (entries, has_encrypted, None, None, missing)
                }
                Err(Failure::NeedsPassword) => {
                    let mut tried = 0_u32;
                    let mut found = None;
                    for pw in passwords {
                        match sevenz_cli::list_entries_partial(
                            first,
                            Some(pw),
                            seven_zip_path,
                            cancel,
                            known_missing_part.as_deref(),
                        ) {
                            Ok((entries, has_encrypted, missing)) => {
                                found = Some((entries, has_encrypted, Some(pw.clone()), missing));
                                break;
                            }
                            Err(
                                Failure::NeedsPassword
                                | Failure::WrongPassword
                                | Failure::Damaged(_),
                            ) => {
                                tried += 1;
                            }
                            Err(failure) => return Err(unpack::problem(failure)),
                        }
                    }
                    let Some((entries, has_encrypted, pw, missing)) = found else {
                        return Ok(locked(tried));
                    };
                    (entries, has_encrypted, pw, None, missing)
                }
                Err(failure) => return Err(unpack::problem(failure)),
            }
        }
        Format::TarCompressed => {
            if let Some(part) = known_missing_part {
                return Err(UnpackProblem::MissingPart { part });
            }
            let cache_dir = tar_cache_dir.join(archive_cache_key(set));
            let existing = unpack::find_single_file(&cache_dir);
            let (inner_tar, used_pw) = if let Some(cached) = existing {
                (cached, None)
            } else {
                let _ = fs::remove_dir_all(&cache_dir);
                fs::create_dir_all(&cache_dir).map_err(|error| UnpackProblem::Write {
                    path: cache_dir.display().to_string(),
                    detail: error.to_string(),
                })?;
                let candidates =
                    std::iter::once(None).chain(passwords.iter().map(|pw| Some(pw.as_str())));
                let mut tried = 0_u32;
                let mut found = None;
                for pw in candidates {
                    match unpack::unpack_tar_outer_to(set, pw, seven_zip_path, &cache_dir, cancel) {
                        Ok(path) => {
                            found = Some((path, pw.map(str::to_owned)));
                            break;
                        }
                        Err(Failure::NeedsPassword) if pw.is_none() => {}
                        Err(
                            Failure::NeedsPassword | Failure::WrongPassword | Failure::Damaged(_),
                        ) if pw.is_some() => {
                            tried += 1;
                        }
                        Err(failure) => {
                            let _ = fs::remove_dir_all(&cache_dir);
                            return Err(unpack::problem(failure));
                        }
                    }
                }
                match found {
                    Some(res) => res,
                    None => {
                        let _ = fs::remove_dir_all(&cache_dir);
                        return Ok(locked(tried));
                    }
                }
            };
            let (entries, has_encrypted) =
                sevenz_cli::list_entries(&inner_tar, None, seven_zip_path, cancel)
                    .map_err(unpack::problem)?;
            (entries, has_encrypted, used_pw, Some(inner_tar), None)
        }
    };

    let (entries, total_files, total_bytes) = clean_entries(raw_entries);
    let unlocked = !has_encrypted || used_password.is_some();
    Ok(InspectOutcome::Opened {
        info: BrowseArchiveInfo {
            archive_path,
            name,
            stem,
            format,
            folder,
            parts_count,
            size_bytes,
            has_encrypted,
            unlocked,
            total_files,
            total_bytes,
            entries,
            missing_part,
        },
        used_password,
        cached_inner_tar,
    })
}

/// Expands a list of selected archive paths (files and/or virtual or explicit folders) into the
/// deduplicated set of matching entries in archive order, excluding clutter and symlinks.
pub fn expand_selection(entries: &[ArchiveEntry], selected_paths: &[String]) -> ExpandedSelection {
    let prefixes: Vec<String> = selected_paths
        .iter()
        .map(|p| normalize_entry_path(p))
        .filter(|p| !p.is_empty())
        .collect();
    if prefixes.is_empty() {
        return ExpandedSelection {
            entry_indices: Vec::new(),
            entry_paths: Vec::new(),
            file_count: 0,
            total_bytes: 0,
        };
    }
    let dir_prefixes: Vec<String> = prefixes.iter().map(|p| format!("{p}/")).collect();
    let mut seen = HashSet::new();
    let mut entry_indices = Vec::new();
    let mut entry_paths = Vec::new();
    let mut file_count = 0_u64;
    let mut total_bytes = 0_u64;

    for entry in entries {
        if clutter::is_clutter(&entry.path) || entry.is_symlink {
            continue;
        }
        let norm = normalize_entry_path(&entry.path);
        let matches =
            prefixes.contains(&norm) || dir_prefixes.iter().any(|prefix| norm.starts_with(prefix));
        if !matches || !seen.insert(entry.index) {
            continue;
        }
        entry_indices.push(entry.index);
        entry_paths.push(norm);
        if !entry.is_dir {
            file_count = file_count.saturating_add(1);
            total_bytes = total_bytes.saturating_add(entry.size);
        }
    }

    ExpandedSelection {
        entry_indices,
        entry_paths,
        file_count,
        total_bytes,
    }
}

/// Extracts a single regular file entry into `view_files_dir/<archive-key>/<relative-path>` so it
/// can be launched with its default application while preserving its filename and extension.
#[allow(clippy::too_many_arguments)]
pub fn extract_entry_for_open(
    set: &ArchiveSet,
    entry: &ArchiveEntry,
    passwords: &[String],
    view_files_dir: &Path,
    cached_inner_tar: Option<&Path>,
    disks: &dyn DiskSpace,
    seven_zip_path: Option<&Path>,
    cancel: &CancelToken,
) -> Result<OpenEntryResult, UnpackProblem> {
    if entry.is_dir || entry.is_symlink {
        return Err(UnpackProblem::Unsupported {
            detail: "only regular files can be opened".to_owned(),
        });
    }
    let rel = files::safe_relative(&entry.path).ok_or_else(|| UnpackProblem::Unsupported {
        detail: format!("unsafe archive entry path: {}", entry.path),
    })?;
    let bucket_dir = view_files_dir.join(archive_cache_key(set));
    fs::create_dir_all(&bucket_dir).map_err(|error| UnpackProblem::Write {
        path: bucket_dir.display().to_string(),
        detail: error.to_string(),
    })?;
    unpack::check_room(disks, &bucket_dir, entry.size).map_err(unpack::problem)?;

    let dest_path = bucket_dir.join(&rel);
    let first = set.first().ok_or_else(|| UnpackProblem::MissingPart {
        part: set.part_name(1),
    })?;
    let leading = set.leading_parts();

    let candidates: Vec<(Option<usize>, Option<&str>)> = if entry.encrypted {
        if passwords.is_empty() {
            return Err(UnpackProblem::NeedsPassword);
        }
        passwords
            .iter()
            .enumerate()
            .map(|(idx, pw)| (Some(idx + 1), Some(pw.as_str())))
            .collect()
    } else {
        std::iter::once((None, None))
            .chain(
                passwords
                    .iter()
                    .enumerate()
                    .map(|(idx, pw)| (Some(idx + 1), Some(pw.as_str()))),
            )
            .collect()
    };

    let mut tried = 0_u32;
    for (password_index, password) in candidates {
        let attempt = match set.format {
            Format::Zip => {
                zips::extract_entry_to(&leading, entry.index, password, &dest_path).map(|_| ())
            }
            Format::Rar => unpack::extract_single_rar_entry_to(
                first,
                entry.index,
                password,
                &bucket_dir,
                cancel,
            ),
            Format::SevenZip => sevenz_cli::unpack_selected(
                sevenz_cli::UnpackArgs {
                    archive: first,
                    password,
                    seven_zip_path,
                    work_folder: &bucket_dir,
                    listing: Listing {
                        bytes: entry.size,
                        files: 1,
                    },
                    cancel,
                    pause: &PauseToken::new(),
                },
                std::slice::from_ref(&entry.path),
                &mut |_| {},
            ),
            Format::TarCompressed => {
                let mut stage_dir_owned: Option<PathBuf> = None;
                let inner_tar = if let Some(cached) = cached_inner_tar
                    && cached.is_file()
                {
                    cached.to_path_buf()
                } else {
                    let stage_dir = bucket_dir.join(format!(".hodoku-tar-{}", std::process::id()));
                    let _ = fs::remove_dir_all(&stage_dir);
                    fs::create_dir_all(&stage_dir).map_err(|error| UnpackProblem::Write {
                        path: stage_dir.display().to_string(),
                        detail: error.to_string(),
                    })?;
                    let res = unpack::unpack_tar_outer_to(
                        set,
                        password,
                        seven_zip_path,
                        &stage_dir,
                        cancel,
                    );
                    stage_dir_owned = Some(stage_dir);
                    match res {
                        Ok(p) => p,
                        Err(failure) => return Err(unpack::problem(failure)),
                    }
                };
                let _stage_guard = stage_dir_owned
                    .as_deref()
                    .map(|path| WorkDirGuard::new(path, None));
                sevenz_cli::unpack_selected(
                    sevenz_cli::UnpackArgs {
                        archive: &inner_tar,
                        password: None,
                        seven_zip_path,
                        work_folder: &bucket_dir,
                        listing: Listing {
                            bytes: entry.size,
                            files: 1,
                        },
                        cancel,
                        pause: &PauseToken::new(),
                    },
                    std::slice::from_ref(&entry.path),
                    &mut |_| {},
                )
            }
        };

        match (password, attempt) {
            (_, Ok(())) => {
                if !dest_path.is_file() {
                    return Err(UnpackProblem::Damaged {
                        detail: format!("couldn't locate {} after extracting", entry.path),
                    });
                }
                return Ok(OpenEntryResult {
                    path: dest_path,
                    used_password: password.map(str::to_owned),
                    password_index,
                });
            }
            (None, Err(Failure::NeedsPassword)) => {}
            (
                Some(_),
                Err(Failure::NeedsPassword | Failure::WrongPassword | Failure::Damaged(_)),
            ) => {
                let _ = fs::remove_file(&dest_path);
                tried += 1;
            }
            (_, Err(failure)) => {
                let _ = fs::remove_file(&dest_path);
                return Err(unpack::problem(failure));
            }
        }
    }

    Err(if tried == 0 {
        UnpackProblem::NeedsPassword
    } else {
        UnpackProblem::WrongPassword { tried }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use std::process::Command;
    use tempfile::TempDir;
    use zip::write::SimpleFileOptions;
    use zip::{AesMode, CompressionMethod, ZipWriter};

    use crate::room::DriveSpace;
    use crate::sevenz_bin;
    use crate::unpack::{
        Conflict, ConflictAction, ConflictResolution, SelectiveRequest, UnpackPlace, sets_among,
        temp_work_folder_in,
    };

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/archives/");

    struct Roomy;
    impl DiskSpace for Roomy {
        fn free(&self, _folder: &Path) -> Option<DriveSpace> {
            None
        }
    }

    fn keep_both(_: &Conflict) -> Option<ConflictResolution> {
        Some(ConflictResolution {
            action: ConflictAction::KeepBoth,
            apply_to_all: false,
        })
    }

    fn the_set(path: &Path) -> ArchiveSet {
        let mut sets = sets_among(&[path.to_path_buf()]);
        assert_eq!(sets.len(), 1);
        sets.remove(0)
    }

    fn fixture(name: &str, dir: &Path, as_name: &str) -> PathBuf {
        let dest = dir.join(as_name);
        fs::copy(format!("{FIXTURES}{name}"), &dest).unwrap();
        dest
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])], password: Option<&str>) {
        let mut writer = ZipWriter::new(File::create(path).unwrap());
        for (name, data) in entries {
            if name.ends_with('/') {
                writer
                    .add_directory(*name, SimpleFileOptions::default())
                    .unwrap();
                continue;
            }
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            let opts = match password {
                Some(pw) => opts.with_aes_encryption(AesMode::Aes256, pw),
                None => opts,
            };
            writer.start_file(*name, opts).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    fn run_7z(args: &[&str], work_dir: &Path) {
        let exe = sevenz_bin::find_7z(None).expect("bundled 7z.exe missing");
        let status = Command::new(exe)
            .args(args)
            .current_dir(work_dir)
            .status()
            .unwrap();
        assert!(status.success(), "7z failed with {status}");
    }

    #[test]
    fn normalizes_paths_and_expands_virtual_folders() {
        let entries = vec![
            ArchiveEntry {
                index: 0,
                path: "docs/a.txt".to_owned(),
                size: 10,
                is_dir: false,
                is_symlink: false,
                encrypted: false,
                packed_size: None,
                modified_ms: None,
                method: None,
                crc: None,
            },
            ArchiveEntry {
                index: 1,
                path: "docs/sub/b.txt".to_owned(),
                size: 20,
                is_dir: false,
                is_symlink: false,
                encrypted: false,
                packed_size: None,
                modified_ms: None,
                method: None,
                crc: None,
            },
            ArchiveEntry {
                index: 2,
                path: "docs/Thumbs.db".to_owned(),
                size: 99,
                is_dir: false,
                is_symlink: false,
                encrypted: false,
                packed_size: None,
                modified_ms: None,
                method: None,
                crc: None,
            },
            ArchiveEntry {
                index: 3,
                path: "docs/link".to_owned(),
                size: 5,
                is_dir: false,
                is_symlink: true,
                encrypted: false,
                packed_size: None,
                modified_ms: None,
                method: None,
                crc: None,
            },
            ArchiveEntry {
                index: 4,
                path: "other.txt".to_owned(),
                size: 3,
                is_dir: false,
                is_symlink: false,
                encrypted: false,
                packed_size: None,
                modified_ms: None,
                method: None,
                crc: None,
            },
        ];

        let expanded = expand_selection(&entries, &["./docs/".to_owned(), "docs/a.txt".to_owned()]);
        assert_eq!(expanded.entry_indices, vec![0, 1]);
        assert_eq!(expanded.entry_paths, vec!["docs/a.txt", "docs/sub/b.txt"]);
        assert_eq!(expanded.file_count, 2);
        assert_eq!(expanded.total_bytes, 30);
    }

    #[test]
    fn inspects_opens_and_selectively_extracts_zip_and_encrypted_zip() {
        let dir = TempDir::new().unwrap();
        let temp_session = ViewTempSession::at(dir.path().join("view-tmp"));
        let zip_path = dir.path().join("Pack.zip");
        make_zip(
            &zip_path,
            &[
                ("Thumbs.db", b"junk"),
                ("docs/readme.txt", b"hello"),
                ("docs/nested/note.md", b"world"),
                ("root.bin", b"1234"),
            ],
            None,
        );
        let set = the_set(&zip_path);
        let cancel = CancelToken::new();

        let InspectOutcome::Opened { info, .. } =
            inspect_archive(&set, &[], &temp_session.tar_cache_dir(), None, &cancel).unwrap()
        else {
            panic!("expected opened");
        };
        assert_eq!(info.total_files, 3);
        assert!(info.unlocked);
        assert!(!info.has_encrypted);

        let readme = info
            .entries
            .iter()
            .find(|e| e.path == "docs/readme.txt")
            .unwrap();
        assert_eq!(
            preview_entry(&set, readme, None, &[], true).unwrap().0,
            b"hello"
        );
        let opened = extract_entry_for_open(
            &set,
            readme,
            &[],
            &temp_session.files_dir(),
            None,
            &Roomy,
            None,
            &cancel,
        )
        .unwrap();
        assert_eq!(opened.path.file_name().unwrap(), "readme.txt");
        assert_eq!(fs::read(&opened.path).unwrap(), b"hello");

        let out_dir = dir.path().join("selected-out");
        let sel = expand_selection(&info.entries, &["docs/nested".to_owned()]);
        let work_folder = temp_work_folder_in(&out_dir);
        let unpacked = unpack::unpack_selected(
            &SelectiveRequest {
                set: &set,
                passwords: &[],
                entry_indices: &sel.entry_indices,
                entry_paths: &sel.entry_paths,
                strip_prefix: Some("docs"),
                expected_bytes: sel.total_bytes,
                expected_files: sel.file_count,
                cached_inner_tar: None,
                target_folder: &out_dir,
                work_folder: &work_folder,
                disks: &Roomy,
                cancel: &cancel,
                pause: &PauseToken::new(),
                seven_zip_path: None,
                allow_parallel_zip: true,
                allow_partial: false,
                work_ledger: None,
            },
            &mut |_| {},
            &mut keep_both,
        )
        .unwrap();
        assert_eq!(unpacked.files.len(), 1);
        assert_eq!(fs::read(out_dir.join("nested/note.md")).unwrap(), b"world");
        assert!(!out_dir.join("root.bin").exists());

        // Visible-header encrypted ZIP opens for browsing, prompts when opening a file.
        let enc_path = dir.path().join("Enc.zip");
        make_zip(&enc_path, &[("secret.txt", b"top-secret")], Some("pw9"));
        let enc_set = the_set(&enc_path);
        let InspectOutcome::Opened { info: enc_info, .. } =
            inspect_archive(&enc_set, &[], &temp_session.tar_cache_dir(), None, &cancel).unwrap()
        else {
            panic!("expected visible-header encrypted zip to open");
        };
        assert!(enc_info.has_encrypted);
        assert!(!enc_info.unlocked);
        let secret = &enc_info.entries[0];
        assert_eq!(
            extract_entry_for_open(
                &enc_set,
                secret,
                &[],
                &temp_session.files_dir(),
                None,
                &Roomy,
                None,
                &cancel,
            ),
            Err(UnpackProblem::NeedsPassword)
        );
        let enc_opened = extract_entry_for_open(
            &enc_set,
            secret,
            &["pw9".to_owned()],
            &temp_session.files_dir(),
            None,
            &Roomy,
            None,
            &cancel,
        )
        .unwrap();
        assert_eq!(fs::read(&enc_opened.path).unwrap(), b"top-secret");

        assert!(temp_session.root().exists());
        temp_session.cleanup();
        assert!(!temp_session.root().exists());
    }

    #[test]
    fn inspects_hidden_rar_and_extracts_selected_rar_entry_with_real_name() {
        let dir = TempDir::new().unwrap();
        let temp_session = ViewTempSession::at(dir.path().join("view-tmp"));
        let rar_path = fixture("rar5-hpsw.rar", dir.path(), "Hidden.rar");
        let set = the_set(&rar_path);
        let cancel = CancelToken::new();

        assert!(matches!(
            inspect_archive(&set, &[], &temp_session.tar_cache_dir(), None, &cancel).unwrap(),
            InspectOutcome::Locked { tried: 0, .. }
        ));
        assert!(matches!(
            inspect_archive(
                &set,
                &["nope".to_owned()],
                &temp_session.tar_cache_dir(),
                None,
                &cancel
            )
            .unwrap(),
            InspectOutcome::Locked { tried: 1, .. }
        ));
        let InspectOutcome::Opened {
            info,
            used_password,
            ..
        } = inspect_archive(
            &set,
            &["password".to_owned()],
            &temp_session.tar_cache_dir(),
            None,
            &cancel,
        )
        .unwrap()
        else {
            panic!("expected unlocked rar");
        };
        assert_eq!(used_password.as_deref(), Some("password"));
        let first_file = info.entries.iter().find(|e| !e.is_dir).unwrap();
        let opened = extract_entry_for_open(
            &set,
            first_file,
            &["password".to_owned()],
            &temp_session.files_dir(),
            None,
            &Roomy,
            None,
            &cancel,
        )
        .unwrap();
        assert_eq!(
            opened.path.file_name().unwrap(),
            Path::new(&first_file.path).file_name().unwrap()
        );
        assert!(opened.path.is_file());
    }

    #[test]
    fn inspects_hidden_7z_and_tar_gz_real_inner_entries() {
        let dir = TempDir::new().unwrap();
        let temp_session = ViewTempSession::at(dir.path().join("view-tmp"));
        let staging = TempDir::new().unwrap();
        fs::create_dir_all(staging.path().join("sub")).unwrap();
        fs::write(staging.path().join("root.txt"), b"root").unwrap();
        fs::write(staging.path().join("sub/inner.txt"), b"inner").unwrap();

        let sz_path = dir.path().join("Hidden.7z");
        run_7z(
            &[
                "a",
                "-t7z",
                "-mhe=on",
                "-psecret",
                "-y",
                &sz_path.to_string_lossy(),
                "*",
            ],
            staging.path(),
        );
        let sz_set = the_set(&sz_path);
        let cancel = CancelToken::new();
        assert!(matches!(
            inspect_archive(&sz_set, &[], &temp_session.tar_cache_dir(), None, &cancel).unwrap(),
            InspectOutcome::Locked { .. }
        ));
        let InspectOutcome::Opened { info: sz_info, .. } = inspect_archive(
            &sz_set,
            &["secret".to_owned()],
            &temp_session.tar_cache_dir(),
            None,
            &cancel,
        )
        .unwrap() else {
            panic!("expected unlocked 7z");
        };
        assert!(sz_info.entries.iter().any(|e| e.path == "sub/inner.txt"));

        let out_dir = dir.path().join("sz-out");
        let sel = expand_selection(&sz_info.entries, &["sub/inner.txt".to_owned()]);
        let work_folder = temp_work_folder_in(&out_dir);
        let unpacked = unpack::unpack_selected(
            &SelectiveRequest {
                set: &sz_set,
                passwords: &["secret".to_owned()],
                entry_indices: &sel.entry_indices,
                entry_paths: &sel.entry_paths,
                strip_prefix: Some("sub"),
                expected_bytes: sel.total_bytes,
                expected_files: sel.file_count,
                cached_inner_tar: None,
                target_folder: &out_dir,
                work_folder: &work_folder,
                disks: &Roomy,
                cancel: &cancel,
                pause: &PauseToken::new(),
                seven_zip_path: None,
                allow_parallel_zip: true,
                allow_partial: false,
                work_ledger: None,
            },
            &mut |_| {},
            &mut keep_both,
        )
        .unwrap();
        assert_eq!(unpacked.files.len(), 1);
        assert_eq!(fs::read(out_dir.join("inner.txt")).unwrap(), b"inner");

        // .tar.gz lists real inner entries, not just Bundle.tar.
        let tar_path = dir.path().join("Bundle.tar");
        run_7z(
            &["a", "-ttar", "-y", &tar_path.to_string_lossy(), "*"],
            staging.path(),
        );
        let tar_gz_path = dir.path().join("Bundle.tar.gz");
        run_7z(
            &[
                "a",
                "-tgzip",
                "-y",
                &tar_gz_path.to_string_lossy(),
                &tar_path.to_string_lossy(),
            ],
            dir.path(),
        );
        fs::remove_file(&tar_path).unwrap();

        let tgz_set = the_set(&tar_gz_path);
        let InspectOutcome::Opened {
            info: tgz_info,
            cached_inner_tar,
            ..
        } = inspect_archive(&tgz_set, &[], &temp_session.tar_cache_dir(), None, &cancel).unwrap()
        else {
            panic!("expected tar.gz to open");
        };
        assert!(cached_inner_tar.as_deref().is_some_and(Path::is_file));
        assert!(tgz_info.entries.iter().any(|e| e.path == "sub/inner.txt"));

        let inner = tgz_info
            .entries
            .iter()
            .find(|e| e.path == "sub/inner.txt")
            .unwrap();
        let opened = extract_entry_for_open(
            &tgz_set,
            inner,
            &[],
            &temp_session.files_dir(),
            cached_inner_tar.as_deref(),
            &Roomy,
            None,
            &cancel,
        )
        .unwrap();
        assert_eq!(fs::read(&opened.path).unwrap(), b"inner");

        // Suppress unused import warning on `UnpackPlace`.
        let _ = UnpackPlace::InPlace;
    }

    #[test]
    fn list_directory_filtered_hides_non_archives_and_collapses_split_sets() {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("Photos")).unwrap();
        fs::create_dir(dir.path().join(".hodoku-work-123")).unwrap();
        fs::write(dir.path().join("notes.txt"), b"ignore").unwrap();
        fs::write(dir.path().join("installer.exe"), b"ignore").unwrap();
        fs::write(dir.path().join("Single.zip"), b"z").unwrap();
        fs::write(dir.path().join("Movie.part1.rar"), b"11").unwrap();
        fs::write(dir.path().join("Movie.part2.rar"), b"222").unwrap();

        let listing = list_directory_filtered(dir.path()).unwrap();
        let names: Vec<(&str, FsEntryKind, usize)> = listing
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.kind, e.parts_count))
            .collect();
        assert_eq!(
            names,
            vec![
                ("Photos", FsEntryKind::Folder, 0),
                ("Movie.part1.rar", FsEntryKind::Archive, 2),
                ("Single.zip", FsEntryKind::Archive, 1),
            ]
        );
        assert_eq!(listing.entries[1].size_bytes, Some(5));
    }

    #[test]
    fn extracts_and_inspects_nested_archive_inline() {
        let dir = TempDir::new().unwrap();
        let temp_session = ViewTempSession::at(dir.path().join("view-tmp"));

        let inner_zip = dir.path().join("Nested.zip");
        make_zip(&inner_zip, &[("hello.txt", b"nested-content")], None);
        let inner_bytes = fs::read(&inner_zip).unwrap();

        let outer_zip = dir.path().join("Outer.zip");
        make_zip(&outer_zip, &[("sub/Nested.zip", &inner_bytes)], None);

        let outer_set = the_set(&outer_zip);
        let cancel = CancelToken::new();
        let InspectOutcome::Opened {
            info: outer_info, ..
        } = inspect_archive(
            &outer_set,
            &[],
            &temp_session.tar_cache_dir(),
            None,
            &cancel,
        )
        .unwrap()
        else {
            panic!("expected outer archive to open");
        };

        let nested_entry = outer_info
            .entries
            .iter()
            .find(|e| e.path == "sub/Nested.zip")
            .unwrap();
        let opened = extract_entry_for_open(
            &outer_set,
            nested_entry,
            &[],
            &temp_session.files_dir(),
            None,
            &Roomy,
            None,
            &cancel,
        )
        .unwrap();
        assert!(unpack::is_supported_archive_path(&opened.path));

        let nested_set = the_set(&opened.path);
        let InspectOutcome::Opened {
            info: nested_info, ..
        } = inspect_archive(
            &nested_set,
            &[],
            &temp_session.tar_cache_dir(),
            None,
            &cancel,
        )
        .unwrap()
        else {
            panic!("expected nested archive to open inline");
        };
        assert!(nested_info.entries.iter().any(|e| e.path == "hello.txt"));
    }

    #[test]
    fn inspects_incomplete_split_rar_with_missing_part_and_readable_entries() {
        let dir = TempDir::new().unwrap();
        let temp_session = ViewTempSession::at(dir.path().join("view-tmp"));
        let part1 = fixture("missing.part1.rar", dir.path(), "Set.part1.rar");
        let set = the_set(&part1);
        let cancel = CancelToken::new();

        let InspectOutcome::Opened { info, .. } =
            inspect_archive(&set, &[], &temp_session.tar_cache_dir(), None, &cancel).unwrap()
        else {
            panic!("expected incomplete split RAR to open partially");
        };
        assert_eq!(info.missing_part.as_deref(), Some("Set.part2.rar"));
        assert!(!info.entries.is_empty());

        let mut saw_ok_or_missing = false;
        for entry in info.entries.iter().filter(|e| !e.is_dir && !e.is_symlink) {
            match extract_entry_for_open(
                &set,
                entry,
                &[],
                &temp_session.files_dir(),
                None,
                &Roomy,
                None,
                &cancel,
            ) {
                Ok(opened) => {
                    assert_eq!(fs::metadata(&opened.path).unwrap().len(), entry.size);
                    saw_ok_or_missing = true;
                }
                Err(UnpackProblem::MissingPart { part }) => {
                    assert_eq!(part, "Set.part2.rar");
                    let dest = temp_session
                        .files_dir()
                        .join(archive_cache_key(&set))
                        .join(files::safe_relative(&entry.path).unwrap());
                    assert!(!dest.exists());
                    saw_ok_or_missing = true;
                }
                Err(other) => panic!("unexpected error for {}: {other:?}", entry.path),
            }
        }
        assert!(saw_ok_or_missing);
    }
}
