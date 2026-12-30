//! Safe path sanitization, progress-tracked output writing, conflict-aware placement, and Recycle Bin helpers.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use super::{
    Conflict, ConflictAction, ConflictResolution, Failure, Progress, UnpackPlace, clutter,
};
use crate::cancel::CancelToken;
use crate::pause::PauseToken;

/// Per-destination locks serializing final placement so parallel extractions to the same folder never race.
fn place_locks() -> &'static Mutex<HashMap<String, Arc<Mutex<()>>>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    LOCKS.get_or_init(Mutex::default)
}

fn destination_lock(folder: &Path) -> Arc<Mutex<()>> {
    let key = fs::canonicalize(folder)
        .unwrap_or_else(|_| folder.to_path_buf())
        .to_string_lossy()
        .to_lowercase();
    let mut map = place_locks()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(map.entry(key).or_insert_with(|| Arc::new(Mutex::new(()))))
}

static WORK_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Chunk size for buffered reads and writes.
const BUFFER_SIZE: usize = 256 * 1024;

/// Names Windows reserves for devices, forbidden regardless of extension.
const DEVICE_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Returns a unique temporary work folder path inside `destination` so renames stay on the same drive.
pub fn temp_work_folder_in(destination: &Path) -> PathBuf {
    let id = WORK_COUNTER.fetch_add(1, Ordering::Relaxed);
    destination.join(format!(".hodoku-work-{}-{id}", std::process::id()))
}

/// Replaces characters Windows refuses in filenames (`<>:"/\|?*` and control characters) with `_`.
pub fn without_refused_characters(name: &str) -> String {
    name.chars()
        .map(|character| {
            if character.is_control() || r#"<>:"/\|?*"#.contains(character) {
                '_'
            } else {
                character
            }
        })
        .collect()
}

/// Converts an archive entry path into a safe relative Windows path. Returns `None` for empty paths
/// or paths that attempt to escape via `..`.
pub(crate) fn safe_relative(name: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => return None,
            part => path.push(safe_part(part)),
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

/// Makes one path segment valid on Windows while preserving leading dots (`.gitignore`, `._foo`).
pub(crate) fn safe_part(part: &str) -> String {
    let name = match without_refused_characters(part).trim_end_matches(['.', ' ']) {
        "" => "_".to_owned(),
        kept => kept.to_owned(),
    };
    let device = name.split('.').next().unwrap_or_default();
    if DEVICE_NAMES
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(device.trim_end()))
    {
        format!("_{name}")
    } else {
        name
    }
}

/// `path`, or the first available `"Name (2).ext"`, `"Name (3).ext"`…
pub fn free_name(path: &Path) -> PathBuf {
    available_name(path, false, |_| true)
}

pub fn free_folder_name(path: &Path) -> PathBuf {
    available_name(path, true, |_| true)
}

fn available_name(path: &Path, folder: bool, allowed: impl Fn(&Path) -> bool) -> PathBuf {
    if !path.exists() && allowed(path) {
        return path.to_owned();
    }
    let stem = if folder {
        path.file_name()
    } else {
        path.file_stem()
    }
    .unwrap_or_default()
    .to_string_lossy();
    let ext = if folder { None } else { path.extension() }
        .map(|v| format!(".{}", v.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|number| path.with_file_name(format!("{stem} ({number}){ext}")))
        .find(|candidate| !candidate.exists() && allowed(candidate))
        .expect("available filename")
}

/// Progress- and cancellation-aware writer targeting a temporary work folder.
pub(super) struct Output<'a> {
    folder: PathBuf,
    cancel: &'a CancelToken,
    pause: &'a PauseToken,
    progress: &'a mut dyn FnMut(Progress),
    bytes_done: u64,
    bytes_total: u64,
    files_done: u64,
    files_total: u64,
    pub(super) left_out: Vec<String>,
}

/// An open file being streamed from an archive (used by RAR callbacks).
pub(super) struct EntryFile {
    path: PathBuf,
    file: BufWriterWithPath,
}

struct BufWriterWithPath(io::BufWriter<File>);

impl<'a> Output<'a> {
    pub(super) fn new(
        folder: &Path,
        bytes_total: u64,
        files_total: u64,
        cancel: &'a CancelToken,
        pause: &'a PauseToken,
        progress: &'a mut dyn FnMut(Progress),
    ) -> Self {
        Self {
            folder: folder.to_path_buf(),
            cancel,
            pause,
            progress,
            bytes_done: 0,
            bytes_total,
            files_done: 0,
            files_total,
            left_out: Vec::new(),
        }
    }

    fn place_of(&mut self, name: &str) -> Option<PathBuf> {
        let place = safe_relative(name).map(|relative| self.folder.join(relative));
        if place.is_none() {
            self.left_out.push(name.to_owned());
        }
        place
    }

    pub(super) fn directory(&mut self, name: &str) -> Result<(), Failure> {
        if clutter::is_clutter(name) {
            return Ok(());
        }
        if let Some(path) = self.place_of(name) {
            fs::create_dir_all(&path).map_err(|error| Failure::write(&path, &error))?;
        }
        Ok(())
    }

    /// Streams a file entry from `data`, skipping OS clutter and unsafe paths while respecting
    /// pause and cancel tokens.
    pub(super) fn file(
        &mut self,
        name: &str,
        data: &mut dyn Read,
        modified: Option<SystemTime>,
    ) -> Result<(), Failure> {
        if clutter::is_clutter(name) {
            return io::copy(data, &mut io::sink())
                .map(|_| ())
                .map_err(|error| Failure::read(&error));
        }
        let Some(mut entry) = self.open(name)? else {
            return io::copy(data, &mut io::sink())
                .map(|_| ())
                .map_err(|error| Failure::read(&error));
        };
        let mut buffer = vec![0; BUFFER_SIZE];
        loop {
            if !self.wait_ready() {
                entry.discard();
                return Err(Failure::Cancelled);
            }
            let read = match data.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => {
                    entry.discard();
                    return Err(Failure::read(&error));
                }
            };
            if let Err(failure) = entry.write(&buffer[..read]).and_then(|()| self.wrote(read)) {
                entry.discard();
                return Err(failure);
            }
        }
        entry.close(modified)?;
        self.finish_file();
        Ok(())
    }

    pub(super) fn open(&mut self, name: &str) -> Result<Option<EntryFile>, Failure> {
        let Some(path) = self.place_of(name) else {
            return Ok(None);
        };
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|error| Failure::write(folder, &error))?;
        }
        let file = File::create(&path).map_err(|error| Failure::write(&path, &error))?;
        Ok(Some(EntryFile {
            path,
            file: BufWriterWithPath(io::BufWriter::with_capacity(BUFFER_SIZE, file)),
        }))
    }

    pub(super) fn wrote(&mut self, count: usize) -> Result<(), Failure> {
        if !self.wait_ready() {
            return Err(Failure::Cancelled);
        }
        self.bytes_done = self.bytes_done.saturating_add(count as u64);
        self.emit_progress();
        Ok(())
    }

    pub(super) fn finish_file(&mut self) {
        self.files_done = self.files_done.saturating_add(1);
        self.emit_progress();
    }

    fn emit_progress(&mut self) {
        let bytes_done = self.bytes_done.min(self.bytes_total);
        let files_done = self.files_done.min(self.files_total);
        (self.progress)(Progress {
            bytes_done,
            bytes_total: self.bytes_total,
            files_done,
            files_total: self.files_total,
        });
    }

    pub(super) fn leave_out(&mut self, name: &str) {
        self.left_out.push(name.to_owned());
    }

    pub(super) fn wait_ready(&self) -> bool {
        self.pause.wait_if_paused(self.cancel)
    }

    pub(super) fn folder(&self) -> &Path {
        &self.folder
    }

    pub(super) fn cancel_token(&self) -> &CancelToken {
        self.cancel
    }

    pub(super) fn pause_token(&self) -> &PauseToken {
        self.pause
    }

    pub(super) fn counters(&self) -> (u64, u64) {
        (self.bytes_done, self.files_done)
    }

    pub(super) fn set_counters(&mut self, bytes_done: u64, files_done: u64) {
        if self.bytes_done != bytes_done || self.files_done != files_done {
            self.bytes_done = bytes_done;
            self.files_done = files_done;
            self.emit_progress();
        }
    }
}

impl EntryFile {
    pub(super) fn write(&mut self, data: &[u8]) -> Result<(), Failure> {
        self.file
            .0
            .write_all(data)
            .map_err(|error| Failure::write(&self.path, &error))
    }

    pub(super) fn close(self, modified: Option<SystemTime>) -> Result<(), Failure> {
        let file = self
            .file
            .0
            .into_inner()
            .map_err(|error| Failure::write(&self.path, error.error()))?;
        if let Some(modified) = modified {
            let _ = file.set_modified(modified);
        }
        Ok(())
    }

    pub(super) fn discard(self) {
        let path = self.path.clone();
        drop(self.file);
        let _ = fs::remove_file(path);
    }
}

/// Removes any `Thumbs.db`, `.DS_Store`, or `__MACOSX` entries that slipped into a work directory
/// (defensive cleanup after 7-Zip extraction). Keeps `desktop.ini`.
pub(super) fn strip_clutter_in_dir(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name.eq_ignore_ascii_case("__MACOSX") {
                let _ = fs::remove_dir_all(&path);
            } else {
                strip_clutter_in_dir(&path);
            }
        } else if name.eq_ignore_ascii_case("Thumbs.db") || name.eq_ignore_ascii_case(".DS_Store") {
            let _ = fs::remove_file(&path);
        }
    }
}

fn relative_name(folder: &Path, target: &Path) -> String {
    target
        .strip_prefix(folder)
        .unwrap_or(target)
        .to_string_lossy()
        .into_owned()
}

fn checked_metadata(path: &Path) -> Result<Option<fs::Metadata>, Failure> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Failure::write(path, &e)),
    };
    #[cfg(windows)]
    let link = {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let link = metadata.is_symlink();
    if link {
        return Err(Failure::Unsupported(format!(
            "cannot merge through a link: {}",
            path.display()
        )));
    }
    Ok(Some(metadata))
}

fn same_contents(source: &Path, target: &Path, cancel: &CancelToken) -> Result<bool, Failure> {
    let mut left = File::open(source).map_err(|e| Failure::read(&e))?;
    let mut right = File::open(target).map_err(|e| Failure::write(target, &e))?;
    let mut a = vec![0; BUFFER_SIZE];
    let mut b = vec![0; BUFFER_SIZE];
    loop {
        if cancel.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        let n = left.read(&mut a).map_err(|e| Failure::read(&e))?;
        if n == 0 {
            return Ok(right
                .read(&mut b[..1])
                .map_err(|e| Failure::write(target, &e))?
                == 0);
        }
        right
            .read_exact(&mut b[..n])
            .map_err(|e| Failure::write(target, &e))?;
        if a[..n] != b[..n] {
            return Ok(false);
        }
    }
}

struct PlannedMove {
    source: PathBuf,
    target: PathBuf,
    recycle_target_first: bool,
}

/// Moves extracted contents from `unpacked` into `folder` according to `place`, asking `on_conflict`
/// for every destination collision before mutating `folder`.
///
/// Returns `(placed_root, extracted_files, skipped_names)`.
pub(super) fn put_beside(
    unpacked: &Path,
    folder: &Path,
    stem: &str,
    place: UnpackPlace,
    on_conflict: &mut dyn FnMut(&Conflict) -> Option<ConflictResolution>,
    cancel: &CancelToken,
) -> Result<(PathBuf, Vec<PathBuf>, Vec<String>), Failure> {
    let placement_lock = destination_lock(folder);
    let _placement_guard = placement_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let mut top: Vec<PathBuf> = fs::read_dir(unpacked)
        .map_err(|error| Failure::write(unpacked, &error))?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    if top.is_empty() {
        let _ = fs::remove_dir(unpacked);
        return Ok((folder.to_path_buf(), Vec::new(), Vec::new()));
    }

    let named = safe_part(stem);
    let is_named = |path: &Path| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(&named))
    };
    let its_own_folder = place == UnpackPlace::Smart && is_named(folder);

    let mut inner: Option<PathBuf> = None;
    if its_own_folder
        && let [only] = top.as_slice()
        && only.is_dir()
        && is_named(only)
    {
        let only = only.clone();
        top = fs::read_dir(&only)
            .map_err(|error| Failure::write(&only, &error))?
            .flatten()
            .map(|entry| entry.path())
            .collect();
        inner = Some(only);
    }

    let in_a_folder = !its_own_folder
        && match place {
            UnpackPlace::Smart => top.len() > 1,
            UnpackPlace::ArchiveFolder => {
                !matches!(top.as_slice(), [only] if only.is_dir() && is_named(only))
            }
            UnpackPlace::InPlace => false,
        };

    // Build candidate (source, target) pairs before mutating `folder`.
    let candidates: Vec<(PathBuf, PathBuf)> = if in_a_folder {
        vec![(unpacked.to_path_buf(), folder.join(safe_part(stem)))]
    } else {
        top.sort_by_cached_key(|path| (!path.is_dir(), path.clone()));
        top.into_iter()
            .map(|source| {
                let name = source.file_name().map(Path::new).unwrap_or(Path::new(stem));
                let target = folder.join(name);
                (source, target)
            })
            .collect()
    };

    // Plan the entire tree before recycling or moving anything.
    let mut planned = Vec::new();
    let mut skipped = Vec::new();
    let mut differing = Vec::new();
    let mut pending: std::collections::VecDeque<_> = candidates
        .into_iter()
        .map(|(source, target)| (source, target, false))
        .collect();
    let mut merge_all = false;
    let mut remembered = None;
    let mut merge_root = None;
    let mut renamed = Vec::new();
    while let Some((source, target, inside_merge)) = pending.pop_front() {
        if cancel.is_cancelled() {
            return Err(Failure::Cancelled);
        }
        let Some(existing) = checked_metadata(&target)? else {
            planned.push(PlannedMove {
                source,
                target,
                recycle_target_first: false,
            });
            continue;
        };
        let incoming = checked_metadata(&source)?
            .ok_or_else(|| Failure::Damaged("missing work item".into()))?;
        let folders = incoming.is_dir() && existing.is_dir();
        let files = incoming.is_file() && existing.is_file();
        let action = if (inside_merge && (folders || files)) || (merge_all && folders) {
            ConflictAction::Merge
        } else if let Some(action) = remembered {
            action
        } else {
            let conflict = Conflict {
                existing_path: target.clone(),
                name: target
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                incoming_is_dir: incoming.is_dir(),
                existing_is_dir: existing.is_dir(),
                differing_files: 0,
            };
            let answer = on_conflict(&conflict).ok_or(Failure::Cancelled)?;
            if answer.apply_to_all {
                if answer.action == ConflictAction::Merge {
                    merge_all = true;
                } else {
                    remembered = Some(answer.action);
                }
            }
            answer.action
        };
        match action {
            ConflictAction::Merge if folders => {
                if !inside_merge {
                    merge_root.get_or_insert_with(|| target.clone());
                }
                for entry in fs::read_dir(&source).map_err(|e| Failure::read(&e))? {
                    let child = entry.map_err(|e| Failure::read(&e))?;
                    pending.push_back((child.path(), target.join(child.file_name()), true));
                }
            }
            ConflictAction::Merge if files => {
                if incoming.len() != existing.len() || !same_contents(&source, &target, cancel)? {
                    differing.push((source, target));
                }
            }
            ConflictAction::Merge => {
                return Err(Failure::Unsupported(
                    "cannot merge a file with a folder".into(),
                ));
            }
            ConflictAction::Replace => planned.push(PlannedMove {
                source,
                target,
                recycle_target_first: true,
            }),
            ConflictAction::Skip => skipped.push(relative_name(folder, &target)),
            ConflictAction::KeepBoth => renamed.push((source, target)),
        }
    }
    if let Some((_, first)) = differing.first() {
        let conflict = Conflict {
            existing_path: first.clone(),
            name: relative_name(folder, first),
            incoming_is_dir: false,
            existing_is_dir: false,
            differing_files: differing.len(),
        };
        let answer = on_conflict(&conflict).ok_or(Failure::Cancelled)?;
        for (source, target) in differing {
            match answer.action {
                ConflictAction::Replace => planned.push(PlannedMove {
                    source,
                    target,
                    recycle_target_first: true,
                }),
                ConflictAction::Skip => skipped.push(relative_name(folder, &target)),
                ConflictAction::KeepBoth => renamed.push((source, target)),
                ConflictAction::Merge => return Err(Failure::Cancelled),
            }
        }
    }
    if !renamed.is_empty() {
        let mut reserved: std::collections::HashSet<_> = planned
            .iter()
            .map(|item| item.target.to_string_lossy().to_lowercase())
            .collect();
        for (source, target) in renamed {
            let target = available_name(&target, source.is_dir(), |path| {
                !reserved.contains(&path.to_string_lossy().to_lowercase())
            });
            reserved.insert(target.to_string_lossy().to_lowercase());
            planned.push(PlannedMove {
                source,
                target,
                recycle_target_first: false,
            });
        }
    }
    if cancel.is_cancelled() {
        return Err(Failure::Cancelled);
    }
    // Execution pass.
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(planned.len());
    for item in planned {
        if item.recycle_target_first {
            // Recycle the entire existing file or folder — never merge folders.
            recycle(&[item.target.as_path()])
                .map_err(|error| Failure::write(&item.target, &error))?;
        }
        if let Err(error) = fs::rename(&item.source, &item.target) {
            for (from, to) in moved.iter().rev() {
                if from != unpacked {
                    let _ = fs::rename(to, from);
                }
            }
            return Err(Failure::write(&item.target, &error));
        }
        moved.push((item.source, item.target));
    }

    if let Some(inner) = inner {
        let _ = fs::remove_dir(inner);
    }
    if !in_a_folder || moved.is_empty() || merge_root.is_some() {
        let _ = fs::remove_dir_all(unpacked);
    }

    let files = moved
        .iter()
        .flat_map(|(_, target)| files_under(target))
        .collect();
    let placed = match moved.as_slice() {
        _ if merge_root.is_some() => merge_root.unwrap_or_else(|| folder.to_owned()),
        [(_, only)] => only.clone(),
        _ => folder.to_path_buf(),
    };
    Ok((placed, files, skipped))
}

/// Every file under `path` (or `path` itself), folders first by name, then their files by name.
pub(super) fn files_under(path: &Path) -> Vec<PathBuf> {
    if !path.is_dir() {
        return vec![path.to_owned()];
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(path)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    entries.sort();
    let (folders, files): (Vec<PathBuf>, Vec<PathBuf>) =
        entries.into_iter().partition(|entry| entry.is_dir());
    let mut all: Vec<PathBuf> = folders
        .iter()
        .flat_map(|folder| files_under(folder))
        .collect();
    all.extend(files);
    all
}

/// Converts `path` into an absolute path without any Windows verbatim (`\\?\`) prefix, as required
/// by `SHFileOperationW`.
pub fn shell_path(path: &Path) -> io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let text = absolute.to_string_lossy();
    if let Some(unc_tail) = text.strip_prefix(r"\\?\UNC\") {
        return Ok(PathBuf::from(format!(r"\\{unc_tail}")));
    }
    if let Some(stripped) = text.strip_prefix(r"\\?\") {
        return Ok(PathBuf::from(stripped));
    }
    Ok(absolute)
}

/// Moves `paths` (files or folders) to the Windows Recycle Bin.
#[cfg(windows)]
pub fn recycle(paths: &[&Path]) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };

    if paths.is_empty() {
        return Ok(());
    }
    let mut from: Vec<u16> = Vec::new();
    for path in paths {
        let normalized = shell_path(path)?;
        from.extend(normalized.as_os_str().encode_wide());
        from.push(0);
    }
    from.push(0);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
        ..Default::default()
    };
    // SAFETY: `operation` is initialized and `from` is double-NUL-terminated and outlives the call.
    let result = unsafe { SHFileOperationW(&mut operation) };
    if result == 0 && operation.fAnyOperationsAborted == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "the Recycle Bin refused the item ({result:#x})"
        )))
    }
}

/// Non-Windows fallback removing files or folders directly (used in cross-platform checks/tests).
#[cfg(not(windows))]
pub fn recycle(paths: &[&Path]) -> io::Result<()> {
    for path in paths {
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        } else if path.exists() {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

/// Converts `SystemTime` to signed Unix epoch milliseconds (`None` if out of `i64` range).
pub(crate) fn system_time_to_ms(time: SystemTime) -> Option<i64> {
    match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(dur) => i64::try_from(dur.as_millis()).ok(),
        Err(err) => {
            let ms = i64::try_from(err.duration().as_millis()).ok()?;
            ms.checked_neg()
        }
    }
}

/// Converts Windows FILETIME (100 ns ticks since 1601-01-01 UTC) to `SystemTime`.
pub(crate) fn from_file_time(ticks: u64) -> Option<SystemTime> {
    const TO_1970: u64 = 11_644_473_600;
    let seconds = ticks / 10_000_000;
    let nanoseconds = (ticks % 10_000_000) * 100;
    let since_1970 = seconds.checked_sub(TO_1970)?;
    SystemTime::UNIX_EPOCH.checked_add(std::time::Duration::new(
        since_1970,
        u32::try_from(nanoseconds).ok()?,
    ))
}

/// Converts MS-DOS local date/time fields stored in ZIP headers into `SystemTime`.
#[cfg(windows)]
pub(crate) fn from_local_time(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> Option<SystemTime> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime};

    let local = SYSTEMTIME {
        wYear: year,
        wMonth: month,
        wDayOfWeek: 0,
        wDay: day,
        wHour: hour,
        wMinute: minute,
        wSecond: second,
        wMilliseconds: 0,
    };
    let mut universal = SYSTEMTIME::default();
    let mut file_time = FILETIME::default();
    // SAFETY: local pointers outlive the call; null time zone uses the machine's local zone.
    let converted = unsafe {
        TzSpecificLocalTimeToSystemTime(std::ptr::null(), &local, &mut universal) != 0
            && SystemTimeToFileTime(&universal, &mut file_time) != 0
    };
    converted
        .then(|| u64::from(file_time.dwHighDateTime) << 32 | u64::from(file_time.dwLowDateTime))
        .and_then(from_file_time)
}

#[cfg(not(windows))]
pub(crate) fn from_local_time(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> Option<SystemTime> {
    let (year, month) = (i64::from(year), i64::from(month));
    let shifted_year = if month <= 2 { year - 1 } else { year };
    let era = shifted_year.div_euclid(400);
    let year_of_era = shifted_year - era * 400;
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let seconds =
        days * 86_400 + i64::from(hour) * 3_600 + i64::from(minute) * 60 + i64::from(second);
    SystemTime::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(u64::try_from(seconds).ok()?))
}
