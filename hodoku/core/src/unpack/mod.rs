//! Shared archive unpacking engine supporting ZIP/CBZ, RAR/CBR, 7z, compressed tarballs,
//! ISO, CAB, and split archives.

pub mod clutter;
pub mod encoding;
pub mod files;
mod joined;
pub(crate) mod rar;
pub mod sets;
pub(crate) mod sevenz_cli;
pub mod zips;

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use self::files::{free_folder_name, free_name, recycle, shell_path, temp_work_folder_in};
pub use self::sets::{
    ArchiveSet, Completeness, Format, context_menu_extensions, is_supported_archive_path,
    sets_among, supported_extensions,
};

use crate::cancel::CancelToken;
use crate::pause::PauseToken;
use crate::room::{self, DiskSpace};
use crate::work_ledger::WorkLedger;

/// Where extracted contents are placed relative to the archive or output folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UnpackPlace {
    /// Single top-level item as-is; multiple top-level items inside a folder named after the archive.
    #[default]
    Smart,
    /// Always inside a folder named after the archive, even when it holds a single item.
    ArchiveFolder,
    /// Always directly into the destination folder, leaving multiple items loose.
    InPlace,
}

/// How to resolve a destination name collision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ConflictAction {
    /// Recycle the existing file or entire folder, then move the new item into place (never merges).
    Replace,
    /// Leave the existing item untouched and skip the incoming one.
    Skip,
    /// Rename the incoming item to `"Name (2)"` / `"Name (2).ext"`.
    KeepBoth,
}

/// Answer returned by a conflict callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConflictResolution {
    pub action: ConflictAction,
    pub apply_to_all: bool,
}

/// Details reported to the caller when an extracted item collides with an existing path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub existing_path: PathBuf,
    pub name: String,
    pub incoming_is_dir: bool,
    pub existing_is_dir: bool,
}

/// Live extraction progress reported in both bytes and file counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: u64,
    pub files_total: u64,
}

/// One entry inside an archive, in archive order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    pub index: u32,
    pub path: String,
    pub size: u64,
    pub is_dir: bool,
    pub is_symlink: bool,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packed_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crc: Option<String>,
}

/// Archive directory listing plus which candidate password (1-based) opened it, if any.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveListing {
    pub entries: Vec<ArchiveEntry>,
    pub password_index: Option<usize>,
    pub used_password: Option<String>,
    #[serde(default)]
    pub has_encrypted: bool,
}

/// Distinct, user-actionable reasons why unpacking failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum UnpackProblem {
    #[error("it requires a password")]
    NeedsPassword,
    #[error("none of the {tried} passwords opened it")]
    WrongPassword { tried: u32 },
    #[error("its part {part} is missing")]
    MissingPart { part: String },
    #[error("it is damaged: {detail}")]
    Damaged { detail: String },
    #[error("Hodoku can't unpack it: {detail}")]
    Unsupported { detail: String },
    #[error("{drive} has {free} bytes free, and it needs {needed}")]
    NoRoom {
        drive: String,
        free: u64,
        needed: u64,
    },
    #[error("couldn't write {path}: {detail}")]
    Write { path: String, detail: String },
}

/// Outcome error when unpacking stops without completing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnpackError {
    Cancelled,
    Problem(UnpackProblem),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    NeedsPassword,
    WrongPassword,
    Missing(String),
    Damaged(String),
    Unsupported(String),
    NoRoom(room::Shortfall),
    Write { path: String, detail: String },
    Cancelled,
}

impl Failure {
    fn read(error: &io::Error) -> Self {
        Self::Damaged(error.to_string())
    }

    fn write(path: &Path, error: &io::Error) -> Self {
        Self::Write {
            path: path.display().to_string(),
            detail: error.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Listing {
    pub(crate) bytes: u64,
    pub(crate) files: u64,
}

/// Parameters for unpacking a single `ArchiveSet`.
pub struct Request<'a> {
    pub set: &'a ArchiveSet,
    /// Candidate passwords tried in order after attempting no password.
    pub passwords: &'a [String],
    pub place: UnpackPlace,
    /// Optional destination folder; defaults to the archive's own folder.
    pub target_folder: Option<&'a Path>,
    /// Temporary work folder created on the destination drive and always removed on exit.
    pub work_folder: &'a Path,
    pub disks: &'a dyn DiskSpace,
    pub cancel: &'a CancelToken,
    pub pause: &'a PauseToken,
    /// Optional explicit override path to `7z.exe`.
    pub seven_zip_path: Option<&'a Path>,
    /// Allows multi-threaded extraction for large ZIP entries (`true` on SSD/default, `false` on HDD).
    pub allow_parallel_zip: bool,
    /// Optional active work-folder ledger for crash/forced-exit startup sweeps.
    pub work_ledger: Option<&'a WorkLedger>,
}

/// Parameters for unpacking a selected subset of entries from an `ArchiveSet`.
pub struct SelectiveRequest<'a> {
    pub set: &'a ArchiveSet,
    /// Candidate passwords tried in order after attempting no password.
    pub passwords: &'a [String],
    pub entry_indices: &'a [u32],
    pub entry_paths: &'a [String],
    /// Optional folder prefix stripped before moving items into `target_folder`.
    pub strip_prefix: Option<&'a str>,
    pub expected_bytes: u64,
    pub expected_files: u64,
    /// Optional cached inner `.tar` file for compressed tarballs (`Format::TarCompressed`).
    pub cached_inner_tar: Option<&'a Path>,
    pub target_folder: &'a Path,
    /// Temporary work folder created on the destination drive and always removed on exit.
    pub work_folder: &'a Path,
    pub disks: &'a dyn DiskSpace,
    pub cancel: &'a CancelToken,
    pub pause: &'a PauseToken,
    /// Optional explicit override path to `7z.exe`.
    pub seven_zip_path: Option<&'a Path>,
    /// Allows multi-threaded extraction for large ZIP entries (`true` on SSD/default, `false` on HDD).
    pub allow_parallel_zip: bool,
    /// Allows best-effort extraction of selected entries from an incomplete split archive.
    pub allow_partial: bool,
    /// Optional active work-folder ledger for crash/forced-exit startup sweeps.
    pub work_ledger: Option<&'a WorkLedger>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unpacked {
    /// Final root path placed (single item, created archive folder, or destination folder).
    pub placed: PathBuf,
    /// Every extracted file path on disk.
    pub files: Vec<PathBuf>,
    /// Total unpacked size in bytes (excluding skipped OS clutter).
    pub bytes: u64,
    /// Total unpacked file count reported by listing (excluding skipped OS clutter).
    pub file_count: u64,
    /// Entries skipped due to safety checks (symlinks, `..` traversal).
    pub left_out: Vec<String>,
    /// Top-level items skipped due to name conflicts (`ConflictAction::Skip`).
    pub skipped: Vec<String>,
    /// 1-based index of the password in `Request::passwords` that succeeded, if any.
    pub password: Option<usize>,
    /// Actual password string that opened the archive, if any.
    pub used_password: Option<String>,
}

/// RAII guard guaranteeing the temporary work directory is always removed on exit and tracked
/// in the optional [`WorkLedger`] until deletion completes.
pub(crate) struct WorkDirGuard<'a> {
    path: &'a Path,
    ledger: Option<&'a WorkLedger>,
}

impl<'a> WorkDirGuard<'a> {
    pub(crate) fn new(path: &'a Path, ledger: Option<&'a WorkLedger>) -> Self {
        if let Some(ledger) = ledger {
            let _ = ledger.record(path, std::process::id());
        }
        Self { path, ledger }
    }
}

impl Drop for WorkDirGuard<'_> {
    fn drop(&mut self) {
        let _ = crate::work_ledger::remove_dir_all_retrying(self.path);
        if !self.path.exists()
            && let Some(ledger) = self.ledger
        {
            let _ = ledger.remove(self.path);
        }
    }
}

/// Unpacks `request.set`, trying no password first then each candidate in `request.passwords`.
/// Reports byte and file progress to `progress`, and delegates collisions to `on_conflict`.
pub fn unpack(
    request: &Request,
    progress: &mut dyn FnMut(Progress),
    on_conflict: &mut dyn FnMut(&Conflict) -> Option<ConflictResolution>,
) -> Result<Unpacked, UnpackError> {
    match request.set.completeness() {
        Completeness::Complete => {}
        Completeness::Missing(part) => {
            return Err(UnpackError::Problem(UnpackProblem::MissingPart { part }));
        }
        Completeness::Unsupported(detail) => {
            return Err(UnpackError::Problem(UnpackProblem::Unsupported { detail }));
        }
    }

    let candidates = std::iter::once(None).chain(
        request
            .passwords
            .iter()
            .map(|password| Some(password.as_str())),
    );
    let mut tried = 0_u32;
    for (index, password) in candidates.enumerate() {
        match (password, attempt(request, password, progress, on_conflict)) {
            (_, Ok(mut unpacked)) => {
                unpacked.password = password.map(|_| index);
                unpacked.used_password = password.map(str::to_owned);
                return Ok(unpacked);
            }
            (_, Err(Failure::Cancelled)) => return Err(UnpackError::Cancelled),
            (None, Err(Failure::NeedsPassword)) => {}
            (
                Some(_),
                Err(Failure::NeedsPassword | Failure::WrongPassword | Failure::Damaged(_)),
            ) => {
                tried += 1;
            }
            (_, Err(failure)) => return Err(UnpackError::Problem(problem(failure))),
        }
    }

    let err = if tried == 0 {
        UnpackProblem::NeedsPassword
    } else {
        UnpackProblem::WrongPassword { tried }
    };
    Err(UnpackError::Problem(err))
}

/// Verify an archive without creating work files or placing any output.
pub fn test_archive(
    set: &ArchiveSet,
    passwords: &[String],
    seven_zip_path: Option<&Path>,
    cancel: &CancelToken,
    pause: &PauseToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<Unpacked, UnpackError> {
    match set.completeness() {
        Completeness::Complete => {}
        Completeness::Missing(part) => {
            return Err(UnpackError::Problem(UnpackProblem::MissingPart { part }));
        }
        Completeness::Unsupported(detail) => {
            return Err(UnpackError::Problem(UnpackProblem::Unsupported { detail }));
        }
    }
    let first = set
        .first()
        .ok_or_else(|| UnpackError::Problem(UnpackProblem::MissingPart { part: set.name() }))?;
    for (index, password) in std::iter::once(None)
        .chain(passwords.iter().map(|pw| Some(pw.as_str())))
        .enumerate()
    {
        match sevenz_cli::test_archive(first, password, seven_zip_path, cancel, pause, progress) {
            Ok(listing) => {
                return Ok(Unpacked {
                    placed: PathBuf::new(),
                    files: Vec::new(),
                    bytes: listing.bytes,
                    file_count: listing.files,
                    left_out: Vec::new(),
                    skipped: Vec::new(),
                    password: password.map(|_| index),
                    used_password: password.map(str::to_owned),
                });
            }
            Err(Failure::NeedsPassword | Failure::WrongPassword) => continue,
            Err(Failure::Cancelled) => return Err(UnpackError::Cancelled),
            Err(error) => return Err(UnpackError::Problem(problem(error))),
        }
    }
    Err(UnpackError::Problem(if passwords.is_empty() {
        UnpackProblem::NeedsPassword
    } else {
        UnpackProblem::WrongPassword {
            tried: passwords.len() as u32,
        }
    }))
}

fn attempt(
    request: &Request,
    password: Option<&str>,
    progress: &mut dyn FnMut(Progress),
    on_conflict: &mut dyn FnMut(&Conflict) -> Option<ConflictResolution>,
) -> Result<Unpacked, Failure> {
    let set = request.set;
    if request.cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }
    let first = set
        .first()
        .ok_or_else(|| Failure::Missing(set.part_name(1)))?;
    let leading = set.leading_parts();
    let target = request.target_folder.unwrap_or_else(|| set.folder());
    if request.target_folder.is_some() {
        fs::create_dir_all(target).map_err(|error| Failure::write(target, &error))?;
    }

    // For compressed tarballs, extract the outer compressed stream into a staging subdir first so
    // we can list the real `.tar` contents, check disk space accurately, and stream real progress.
    let work = request.work_folder;
    let _guard = WorkDirGuard::new(work, request.work_ledger);
    let _ = fs::remove_dir_all(work);
    fs::create_dir_all(work).map_err(|error| Failure::write(work, &error))?;

    let (listing, left_out) = match set.format {
        Format::Zip => {
            let listing = zips::list(&leading)?;
            check_room(request.disks, target, listing.bytes)?;
            let mut output = files::Output::new(
                work,
                listing.bytes,
                listing.files,
                request.cancel,
                request.pause,
                progress,
            );
            let min_bytes = if request.allow_parallel_zip {
                zips::DEFAULT_PARALLEL_ENTRY_MIN_BYTES
            } else {
                u64::MAX
            };
            zips::unpack_with_min_bytes(&leading, password, min_bytes, &mut output)?;
            (listing, std::mem::take(&mut output.left_out))
        }
        Format::Rar => {
            let listing = rar::list(first, password)?;
            check_room(request.disks, target, listing.bytes)?;
            let mut output = files::Output::new(
                work,
                listing.bytes,
                listing.files,
                request.cancel,
                request.pause,
                progress,
            );
            rar::unpack(first, password, &mut output)?;
            (listing, std::mem::take(&mut output.left_out))
        }
        Format::SevenZip => {
            let listing =
                sevenz_cli::list(first, password, request.seven_zip_path, request.cancel)?;
            check_room(request.disks, target, listing.bytes)?;
            sevenz_cli::unpack(
                sevenz_cli::UnpackArgs {
                    archive: first,
                    password,
                    seven_zip_path: request.seven_zip_path,
                    work_folder: work,
                    listing,
                    cancel: request.cancel,
                    pause: request.pause,
                },
                progress,
            )?;
            (listing, Vec::new())
        }
        Format::TarCompressed => {
            let stage_dir = target.join(format!(
                ".hodoku-tar-{}-{}",
                std::process::id(),
                work.file_name().unwrap_or_default().to_string_lossy()
            ));
            let _stage_guard = WorkDirGuard::new(&stage_dir, request.work_ledger);
            let _ = fs::remove_dir_all(&stage_dir);
            fs::create_dir_all(&stage_dir).map_err(|error| Failure::write(&stage_dir, &error))?;

            let outer_listing =
                sevenz_cli::list(first, password, request.seven_zip_path, request.cancel)?;
            check_room(request.disks, target, outer_listing.bytes)?;
            sevenz_cli::unpack(
                sevenz_cli::UnpackArgs {
                    archive: first,
                    password,
                    seven_zip_path: request.seven_zip_path,
                    work_folder: &stage_dir,
                    listing: outer_listing,
                    cancel: request.cancel,
                    pause: request.pause,
                },
                &mut |_| {},
            )?;

            let inner_tar = find_single_file(&stage_dir).ok_or_else(|| {
                Failure::Damaged("compressed tar archive did not contain a .tar file".to_owned())
            })?;
            let inner_listing =
                sevenz_cli::list(&inner_tar, None, request.seven_zip_path, request.cancel)?;
            check_room(request.disks, target, inner_listing.bytes)?;
            sevenz_cli::unpack(
                sevenz_cli::UnpackArgs {
                    archive: &inner_tar,
                    password: None,
                    seven_zip_path: request.seven_zip_path,
                    work_folder: work,
                    listing: inner_listing,
                    cancel: request.cancel,
                    pause: request.pause,
                },
                progress,
            )?;
            (inner_listing, Vec::new())
        }
    };

    let mut remembered_action = None;
    let (placed, files, skipped) = files::put_beside(
        work,
        target,
        &set.stem,
        request.place,
        on_conflict,
        &mut remembered_action,
    )?;

    Ok(Unpacked {
        placed,
        files,
        bytes: listing.bytes,
        file_count: listing.files,
        left_out,
        skipped,
        password: None,
        used_password: None,
    })
}

/// Unpacks only the requested entries from `request.set` into `request.target_folder`,
/// respecting `request.strip_prefix`, disk space checks, progress, and conflict resolution.
pub fn unpack_selected(
    request: &SelectiveRequest,
    progress: &mut dyn FnMut(Progress),
    on_conflict: &mut dyn FnMut(&Conflict) -> Option<ConflictResolution>,
) -> Result<Unpacked, UnpackError> {
    match request.set.completeness() {
        Completeness::Complete => {}
        Completeness::Missing(_) if request.allow_partial && request.set.first().is_some() => {}
        Completeness::Missing(part) => {
            return Err(UnpackError::Problem(UnpackProblem::MissingPart { part }));
        }
        Completeness::Unsupported(detail) => {
            return Err(UnpackError::Problem(UnpackProblem::Unsupported { detail }));
        }
    }

    let candidates = std::iter::once(None).chain(
        request
            .passwords
            .iter()
            .map(|password| Some(password.as_str())),
    );
    let mut tried = 0_u32;
    for (index, password) in candidates.enumerate() {
        match (
            password,
            attempt_selected(request, password, progress, on_conflict),
        ) {
            (_, Ok(mut unpacked)) => {
                unpacked.password = password.map(|_| index);
                unpacked.used_password = password.map(str::to_owned);
                return Ok(unpacked);
            }
            (_, Err(Failure::Cancelled)) => return Err(UnpackError::Cancelled),
            (None, Err(Failure::NeedsPassword)) => {}
            (
                Some(_),
                Err(Failure::NeedsPassword | Failure::WrongPassword | Failure::Damaged(_)),
            ) => {
                tried += 1;
            }
            (_, Err(failure)) => return Err(UnpackError::Problem(problem(failure))),
        }
    }

    let err = if tried == 0 {
        UnpackProblem::NeedsPassword
    } else {
        UnpackProblem::WrongPassword { tried }
    };
    Err(UnpackError::Problem(err))
}

fn attempt_selected(
    request: &SelectiveRequest,
    password: Option<&str>,
    progress: &mut dyn FnMut(Progress),
    on_conflict: &mut dyn FnMut(&Conflict) -> Option<ConflictResolution>,
) -> Result<Unpacked, Failure> {
    let set = request.set;
    if request.cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }
    let first = set
        .first()
        .ok_or_else(|| Failure::Missing(set.part_name(1)))?;
    let leading = set.leading_parts();
    let target = request.target_folder;
    fs::create_dir_all(target).map_err(|error| Failure::write(target, &error))?;

    let work = request.work_folder;
    let _guard = WorkDirGuard::new(work, request.work_ledger);
    let _ = fs::remove_dir_all(work);
    fs::create_dir_all(work).map_err(|error| Failure::write(work, &error))?;

    check_room(request.disks, target, request.expected_bytes)?;

    let listing = Listing {
        bytes: request.expected_bytes,
        files: request.expected_files,
    };
    let index_set: HashSet<u32> = request.entry_indices.iter().copied().collect();
    let left_out = match set.format {
        Format::Zip => {
            let mut output = files::Output::new(
                work,
                listing.bytes,
                listing.files,
                request.cancel,
                request.pause,
                progress,
            );
            zips::unpack_selected(&leading, &index_set, password, &mut output)?;
            std::mem::take(&mut output.left_out)
        }
        Format::Rar => {
            let mut output = files::Output::new(
                work,
                listing.bytes,
                listing.files,
                request.cancel,
                request.pause,
                progress,
            );
            rar::unpack_selected(first, &index_set, password, &mut output)?;
            std::mem::take(&mut output.left_out)
        }
        Format::SevenZip => {
            sevenz_cli::unpack_selected(
                sevenz_cli::UnpackArgs {
                    archive: first,
                    password,
                    seven_zip_path: request.seven_zip_path,
                    work_folder: work,
                    listing,
                    cancel: request.cancel,
                    pause: request.pause,
                },
                request.entry_paths,
                progress,
            )?;
            Vec::new()
        }
        Format::TarCompressed => {
            let stage_dir = target.join(format!(
                ".hodoku-tar-{}-{}",
                std::process::id(),
                work.file_name().unwrap_or_default().to_string_lossy()
            ));
            let mut _stage_guard: Option<WorkDirGuard<'_>> = None;
            let inner_tar = if let Some(cached) = request.cached_inner_tar
                && cached.is_file()
            {
                cached.to_path_buf()
            } else {
                _stage_guard = Some(WorkDirGuard::new(&stage_dir, request.work_ledger));
                let _ = fs::remove_dir_all(&stage_dir);
                fs::create_dir_all(&stage_dir)
                    .map_err(|error| Failure::write(&stage_dir, &error))?;
                unpack_tar_outer_to(
                    set,
                    password,
                    request.seven_zip_path,
                    &stage_dir,
                    request.cancel,
                )?
            };
            sevenz_cli::unpack_selected(
                sevenz_cli::UnpackArgs {
                    archive: &inner_tar,
                    password: None,
                    seven_zip_path: request.seven_zip_path,
                    work_folder: work,
                    listing,
                    cancel: request.cancel,
                    pause: request.pause,
                },
                request.entry_paths,
                progress,
            )?;
            Vec::new()
        }
    };

    let source_dir = if let Some(prefix) = request.strip_prefix
        && let Some(rel) = files::safe_relative(prefix)
        && work.join(&rel).is_dir()
    {
        work.join(rel)
    } else {
        work.to_path_buf()
    };

    let mut remembered_action = None;
    let (placed, files, skipped) = files::put_beside(
        &source_dir,
        target,
        &set.stem,
        UnpackPlace::InPlace,
        on_conflict,
        &mut remembered_action,
    )?;

    Ok(Unpacked {
        placed,
        files,
        bytes: listing.bytes,
        file_count: listing.files,
        left_out,
        skipped,
        password: None,
        used_password: None,
    })
}

pub(crate) fn unpack_tar_outer_to(
    set: &ArchiveSet,
    password: Option<&str>,
    seven_zip_path: Option<&Path>,
    stage_dir: &Path,
    cancel: &CancelToken,
) -> Result<PathBuf, Failure> {
    let first = set
        .first()
        .ok_or_else(|| Failure::Missing(set.part_name(1)))?;
    let outer_listing = sevenz_cli::list(first, password, seven_zip_path, cancel)?;
    let pause = PauseToken::new();
    sevenz_cli::unpack(
        sevenz_cli::UnpackArgs {
            archive: first,
            password,
            seven_zip_path,
            work_folder: stage_dir,
            listing: outer_listing,
            cancel,
            pause: &pause,
        },
        &mut |_| {},
    )?;
    find_single_file(stage_dir).ok_or_else(|| {
        Failure::Damaged("compressed tar archive did not contain a .tar file".to_owned())
    })
}

pub(crate) fn extract_single_rar_entry_to(
    first: &Path,
    entry_index: u32,
    password: Option<&str>,
    dest_dir: &Path,
    cancel: &CancelToken,
) -> Result<(), Failure> {
    let mut selected = HashSet::new();
    selected.insert(entry_index);
    let pause = PauseToken::new();
    let mut noop = |_p: Progress| {};
    let mut output = files::Output::new(dest_dir, 0, 1, cancel, &pause, &mut noop);
    rar::unpack_selected(first, &selected, password, &mut output)
}

pub(crate) fn find_single_file(dir: &Path) -> Option<PathBuf> {
    let mut found = None;
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.is_file() {
            if found.is_some() {
                return None;
            }
            found = Some(path);
        }
    }
    found
}

pub(crate) fn check_room(disks: &dyn DiskSpace, target: &Path, bytes: u64) -> Result<(), Failure> {
    if let Some(space) = disks.free(target)
        && let Some(shortfall) = room::shortfall(&space, bytes)
    {
        return Err(Failure::NoRoom(shortfall));
    }
    Ok(())
}

pub(crate) fn problem(failure: Failure) -> UnpackProblem {
    match failure {
        Failure::NeedsPassword => UnpackProblem::NeedsPassword,
        Failure::WrongPassword => UnpackProblem::WrongPassword { tried: 1 },
        Failure::Missing(part) => UnpackProblem::MissingPart { part },
        Failure::Damaged(detail) => UnpackProblem::Damaged { detail },
        Failure::Unsupported(detail) => UnpackProblem::Unsupported { detail },
        Failure::NoRoom(shortfall) => UnpackProblem::NoRoom {
            drive: shortfall.drive,
            free: shortfall.free,
            needed: shortfall.needed,
        },
        Failure::Write { path, detail } => UnpackProblem::Write { path, detail },
        Failure::Cancelled => UnpackProblem::Damaged {
            detail: "stopped".to_owned(),
        },
    }
}

/// Outcome of probing an archive's encryption status before starting batch extraction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreflightResult {
    /// Archive can be extracted immediately (optionally with `used_password`).
    Ready {
        used_password: Option<String>,
        estimated_bytes: Option<u64>,
        estimated_files: Option<u64>,
    },
    /// Archive requires a password not satisfied by any candidate tested.
    NeedsPassword { tried: u32 },
    /// Archive is missing parts, damaged, or unsupported — let normal extraction report the error.
    PassThrough,
}

/// Checks whether `set` can be opened with no password or one of `passwords` without extracting to disk.
pub fn preflight_password(
    set: &ArchiveSet,
    passwords: &[String],
    seven_zip_path: Option<&Path>,
    cancel: &CancelToken,
) -> PreflightResult {
    if !matches!(set.completeness(), Completeness::Complete) {
        return PreflightResult::PassThrough;
    }
    let Some(first) = set.first() else {
        return PreflightResult::PassThrough;
    };
    let leading = set.leading_parts();

    match set.format {
        Format::Zip => {
            let Ok((entries, has_encrypted)) = zips::list_entries_raw(&leading) else {
                return PreflightResult::PassThrough;
            };
            let (mut bytes, mut files) = (0_u64, 0_u64);
            let mut probe_idx = None;
            for entry in &entries {
                if clutter::is_clutter(&entry.path) || entry.is_dir || entry.is_symlink {
                    continue;
                }
                bytes = bytes.saturating_add(entry.size);
                files = files.saturating_add(1);
                if entry.encrypted && probe_idx.is_none() {
                    probe_idx = Some(entry.index);
                }
            }
            if !has_encrypted || probe_idx.is_none() {
                return PreflightResult::Ready {
                    used_password: None,
                    estimated_bytes: Some(bytes),
                    estimated_files: Some(files),
                };
            }
            let idx = probe_idx.unwrap_or(0);
            let mut tried = 0_u32;
            for pw in passwords {
                match zips::verify_password(&leading, idx, Some(pw)) {
                    Ok(()) => {
                        return PreflightResult::Ready {
                            used_password: Some(pw.clone()),
                            estimated_bytes: Some(bytes),
                            estimated_files: Some(files),
                        };
                    }
                    Err(Failure::WrongPassword | Failure::NeedsPassword | Failure::Damaged(_)) => {
                        tried += 1;
                    }
                    Err(_) => return PreflightResult::PassThrough,
                }
            }
            PreflightResult::NeedsPassword { tried }
        }
        Format::Rar => {
            let (entries, has_encrypted, header_pw) = match rar::list_entries(first, None) {
                Ok((entries, has_enc)) => (entries, has_enc, None),
                Err(Failure::NeedsPassword) => {
                    let mut tried = 0_u32;
                    let mut found = None;
                    for pw in passwords {
                        match rar::list_entries(first, Some(pw)) {
                            Ok((entries, has_enc)) => {
                                found = Some((entries, has_enc, Some(pw.clone())));
                                break;
                            }
                            Err(
                                Failure::NeedsPassword
                                | Failure::WrongPassword
                                | Failure::Damaged(_),
                            ) => tried += 1,
                            Err(_) => return PreflightResult::PassThrough,
                        }
                    }
                    let Some(res) = found else {
                        return PreflightResult::NeedsPassword { tried };
                    };
                    res
                }
                Err(_) => return PreflightResult::PassThrough,
            };
            let (mut bytes, mut files) = (0_u64, 0_u64);
            let mut smallest_enc: Option<(u64, u32)> = None;
            for entry in &entries {
                if clutter::is_clutter(&entry.path) || entry.is_dir || entry.is_symlink {
                    continue;
                }
                bytes = bytes.saturating_add(entry.size);
                files = files.saturating_add(1);
                if entry.encrypted
                    && smallest_enc.is_none_or(|(best_size, _)| entry.size < best_size)
                {
                    smallest_enc = Some((entry.size, entry.index));
                }
            }
            if !has_encrypted || smallest_enc.is_none() {
                return PreflightResult::Ready {
                    used_password: header_pw,
                    estimated_bytes: Some(bytes),
                    estimated_files: Some(files),
                };
            }
            let (_, idx) = smallest_enc.unwrap_or((0, 0));
            if let Some(ref pw) = header_pw
                && rar::verify_password(first, idx, Some(pw)).is_ok()
            {
                return PreflightResult::Ready {
                    used_password: header_pw,
                    estimated_bytes: Some(bytes),
                    estimated_files: Some(files),
                };
            }
            let mut tried = 0_u32;
            for pw in passwords {
                match rar::verify_password(first, idx, Some(pw)) {
                    Ok(()) => {
                        return PreflightResult::Ready {
                            used_password: Some(pw.clone()),
                            estimated_bytes: Some(bytes),
                            estimated_files: Some(files),
                        };
                    }
                    Err(Failure::WrongPassword | Failure::NeedsPassword | Failure::Damaged(_)) => {
                        tried += 1;
                    }
                    Err(_) => return PreflightResult::PassThrough,
                }
            }
            PreflightResult::NeedsPassword { tried }
        }
        Format::SevenZip => {
            let (entries, has_encrypted, header_pw) =
                match sevenz_cli::list_entries(first, None, seven_zip_path, cancel) {
                    Ok((entries, has_enc)) => (entries, has_enc, None),
                    Err(Failure::NeedsPassword) => {
                        let mut tried = 0_u32;
                        let mut found = None;
                        for pw in passwords {
                            match sevenz_cli::list_entries(first, Some(pw), seven_zip_path, cancel)
                            {
                                Ok((entries, has_enc)) => {
                                    found = Some((entries, has_enc, Some(pw.clone())));
                                    break;
                                }
                                Err(
                                    Failure::NeedsPassword
                                    | Failure::WrongPassword
                                    | Failure::Damaged(_),
                                ) => tried += 1,
                                Err(_) => return PreflightResult::PassThrough,
                            }
                        }
                        let Some(res) = found else {
                            return PreflightResult::NeedsPassword { tried };
                        };
                        res
                    }
                    Err(_) => return PreflightResult::PassThrough,
                };
            let (mut bytes, mut files) = (0_u64, 0_u64);
            let mut smallest_enc: Option<(u64, String)> = None;
            for entry in &entries {
                if clutter::is_clutter(&entry.path) || entry.is_dir || entry.is_symlink {
                    continue;
                }
                bytes = bytes.saturating_add(entry.size);
                files = files.saturating_add(1);
                if entry.encrypted
                    && smallest_enc
                        .as_ref()
                        .is_none_or(|(best_size, _)| entry.size < *best_size)
                {
                    smallest_enc = Some((entry.size, entry.path.clone()));
                }
            }
            if !has_encrypted || smallest_enc.is_none() {
                return PreflightResult::Ready {
                    used_password: header_pw,
                    estimated_bytes: Some(bytes),
                    estimated_files: Some(files),
                };
            }
            let (_, ref probe_path) = smallest_enc.unwrap_or((0, String::new()));
            if let Some(ref pw) = header_pw
                && sevenz_cli::test_entry(first, probe_path, Some(pw), seven_zip_path, cancel)
                    .is_ok()
            {
                return PreflightResult::Ready {
                    used_password: header_pw,
                    estimated_bytes: Some(bytes),
                    estimated_files: Some(files),
                };
            }
            let mut tried = 0_u32;
            for pw in passwords {
                match sevenz_cli::test_entry(first, probe_path, Some(pw), seven_zip_path, cancel) {
                    Ok(()) => {
                        return PreflightResult::Ready {
                            used_password: Some(pw.clone()),
                            estimated_bytes: Some(bytes),
                            estimated_files: Some(files),
                        };
                    }
                    Err(Failure::WrongPassword | Failure::NeedsPassword | Failure::Damaged(_)) => {
                        tried += 1;
                    }
                    Err(_) => return PreflightResult::PassThrough,
                }
            }
            PreflightResult::NeedsPassword { tried }
        }
        Format::TarCompressed => PreflightResult::Ready {
            used_password: None,
            estimated_bytes: None,
            estimated_files: None,
        },
    }
}

/// Lists every entry inside `set`, trying no password first then each candidate in `passwords`.
pub fn list_entries(
    set: &ArchiveSet,
    passwords: &[String],
    seven_zip_path: Option<&Path>,
    cancel: &CancelToken,
) -> Result<ArchiveListing, UnpackProblem> {
    match set.completeness() {
        Completeness::Complete => {}
        Completeness::Missing(part) => return Err(UnpackProblem::MissingPart { part }),
        Completeness::Unsupported(detail) => return Err(UnpackProblem::Unsupported { detail }),
    }
    let first = set.first().ok_or_else(|| UnpackProblem::MissingPart {
        part: set.part_name(1),
    })?;
    let leading = set.leading_parts();
    let candidates = std::iter::once(None).chain(passwords.iter().map(|pw| Some(pw.as_str())));
    let mut tried = 0_u32;

    for (index, password) in candidates.enumerate() {
        let listed = match set.format {
            Format::Zip => zips::list_entries(&leading, password),
            Format::Rar => rar::list_entries(first, password),
            Format::SevenZip => sevenz_cli::list_entries(first, password, seven_zip_path, cancel)
                .and_then(|(entries, has_encrypted)| {
                    if has_encrypted && password.is_none() {
                        Err(Failure::NeedsPassword)
                    } else {
                        Ok((entries, has_encrypted))
                    }
                }),
            Format::TarCompressed => {
                let stage_dir = std::env::temp_dir().join(format!(
                    "hodoku-list-tar-{}-{}",
                    std::process::id(),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_nanos())
                ));
                let _ = fs::remove_dir_all(&stage_dir);
                let inner_res = fs::create_dir_all(&stage_dir)
                    .map_err(|error| Failure::write(&stage_dir, &error))
                    .and_then(|()| {
                        let _guard = WorkDirGuard::new(&stage_dir, None);
                        let inner_tar =
                            unpack_tar_outer_to(set, password, seven_zip_path, &stage_dir, cancel)?;
                        sevenz_cli::list_entries(&inner_tar, None, seven_zip_path, cancel)
                    });
                match inner_res {
                    Ok(res) => Ok(res),
                    Err(
                        err
                        @ (Failure::NeedsPassword | Failure::WrongPassword | Failure::Cancelled),
                    ) => Err(err),
                    Err(_) => sevenz_cli::list_entries(first, password, seven_zip_path, cancel)
                        .and_then(|(entries, has_encrypted)| {
                            if has_encrypted && password.is_none() {
                                Err(Failure::NeedsPassword)
                            } else {
                                Ok((entries, has_encrypted))
                            }
                        }),
                }
            }
        };
        match (password, listed) {
            (_, Ok((entries, has_encrypted))) => {
                return Ok(ArchiveListing {
                    entries,
                    password_index: password.map(|_| index),
                    used_password: password.map(str::to_owned),
                    has_encrypted,
                });
            }
            (None, Err(Failure::NeedsPassword)) => {}
            (
                Some(_),
                Err(Failure::NeedsPassword | Failure::WrongPassword | Failure::Damaged(_)),
            ) => {
                tried += 1;
            }
            (_, Err(failure)) => return Err(problem(failure)),
        }
    }

    Err(if tried == 0 {
        UnpackProblem::NeedsPassword
    } else {
        UnpackProblem::WrongPassword { tried }
    })
}

/// Reads a single ZIP/CBZ entry's bytes into memory, bounded at `max_bytes`.
pub fn read_zip_entry(
    set: &ArchiveSet,
    entry_index: u32,
    password: Option<&str>,
    max_bytes: u64,
) -> Result<Vec<u8>, UnpackProblem> {
    if set.format != Format::Zip {
        return Err(UnpackProblem::Unsupported {
            detail: "single-entry reading is only supported for ZIP and CBZ archives".to_owned(),
        });
    }
    let leading = set.leading_parts();
    zips::read_entry(&leading, entry_index, password, max_bytes).map_err(problem)
}

/// Streams a single ZIP/CBZ entry to `dest` via a temporary `.part` file.
pub fn extract_zip_entry_to(
    set: &ArchiveSet,
    entry_index: u32,
    password: Option<&str>,
    dest: &Path,
) -> Result<u64, UnpackProblem> {
    if set.format != Format::Zip {
        return Err(UnpackProblem::Unsupported {
            detail: "single-entry extraction is only supported for ZIP and CBZ archives".to_owned(),
        });
    }
    let leading = set.leading_parts();
    zips::extract_entry_to(&leading, entry_index, password, dest).map_err(problem)
}

/// Extracts requested `entry_indices` from a RAR/CBR archive into `dest_dir`.
pub fn extract_rar_entries_to(
    set: &ArchiveSet,
    entry_indices: &[u32],
    password: Option<&str>,
    dest_dir: &Path,
) -> Result<HashMap<u32, PathBuf>, UnpackProblem> {
    if set.format != Format::Rar {
        return Err(UnpackProblem::Unsupported {
            detail: "RAR extraction called on a non-RAR archive".to_owned(),
        });
    }
    let first = set.first().ok_or_else(|| UnpackProblem::MissingPart {
        part: set.part_name(1),
    })?;
    rar::extract_entries_to(first, entry_indices, password, dest_dir).map_err(problem)
}

/// Extracts named archive-relative entries via 7-Zip into `dest_dir`.
pub fn extract_7z_entries_to(
    set: &ArchiveSet,
    entry_paths: &[String],
    password: Option<&str>,
    seven_zip_path: Option<&Path>,
    dest_dir: &Path,
    cancel: &CancelToken,
) -> Result<(), UnpackProblem> {
    if !matches!(set.format, Format::SevenZip | Format::TarCompressed) {
        return Err(UnpackProblem::Unsupported {
            detail: "7-Zip extraction called on a non-7-Zip archive".to_owned(),
        });
    }
    let first = set.first().ok_or_else(|| UnpackProblem::MissingPart {
        part: set.part_name(1),
    })?;
    sevenz_cli::extract_entries_to(
        first,
        entry_paths,
        password,
        seven_zip_path,
        dest_dir,
        cancel,
    )
    .map_err(problem)
}

/// Moves the archive and all of its split parts to the Recycle Bin if and only if nothing was
/// skipped during extraction. Returns `Ok(true)` if recycled, `Ok(false)` if kept due to skips.
pub fn recycle_archive_if_complete(set: &ArchiveSet, unpacked: &Unpacked) -> Result<bool, String> {
    if !unpacked.skipped.is_empty() {
        return Ok(false);
    }
    let parts: Vec<&Path> = set.parts().collect();
    files::recycle(&parts).map_err(|error| error.to_string())?;
    Ok(true)
}
