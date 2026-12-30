//! ZIP and CBZ archive reader via the `zip` crate, with Shift-JIS filename detection,
//! OS clutter filtering, hybrid parallel unpacking for large entries, pause/cancel support,
//! and byte + file progress reporting.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use encoding_rs::Encoding;
use zip::ZipArchive;
use zip::result::ZipError;

use super::clutter;
use super::encoding::{decode_zip_name, detect_zip_encoding};
use super::files::{Output, from_local_time, safe_relative, system_time_to_ms};
use super::joined::Joined;
use super::{ArchiveEntry, Failure, Listing, Progress};

/// Default minimum uncompressed entry size (bytes) eligible for parallel extraction.
/// Small files stay sequential to avoid thread/handle overhead and Windows Defender contention.
pub const DEFAULT_PARALLEL_ENTRY_MIN_BYTES: u64 = 4 * 1024 * 1024;

/// Maximum worker threads used for parallel large-entry extraction.
const MAX_PARALLEL_WORKERS: usize = 4;

/// Read buffer size for parallel worker streams.
const PARALLEL_BUFFER_SIZE: usize = 256 * 1024;

/// Poll interval for forwarding worker progress back to the caller thread.
const PROGRESS_POLL_INTERVAL: Duration = Duration::from_millis(25);

pub(super) fn opens(parts: &[&Path]) -> bool {
    Joined::open(parts)
        .ok()
        .is_some_and(|joined| ZipArchive::new(joined).is_ok())
}

fn open(parts: &[&Path]) -> Result<ZipArchive<Joined>, Failure> {
    let joined = Joined::open(parts).map_err(|error| Failure::read(&error))?;
    ZipArchive::new(joined).map_err(failure)
}

/// Detects whether raw non-UTF-8 entry names in `archive` are encoded in Shift-JIS.
fn detect_archive_encoding(
    archive: &mut ZipArchive<Joined>,
) -> Result<Option<&'static Encoding>, Failure> {
    let mut samples: Vec<(Vec<u8>, Option<String>)> = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(failure)?;
        let raw = entry.name_raw().to_vec();
        let decoded = entry.name().ok().map(|s| s.into_owned());
        samples.push((raw, decoded));
    }
    let refs: Vec<(&[u8], Option<&str>)> = samples
        .iter()
        .map(|(raw, decoded)| (raw.as_slice(), decoded.as_deref()))
        .collect();
    Ok(detect_zip_encoding(&refs))
}

fn resolved_entry_name(
    raw: &[u8],
    zip_name: &str,
    legacy_encoding: Option<&'static Encoding>,
) -> String {
    decode_zip_name(raw, zip_name, legacy_encoding)
}

/// Total unpacked bytes and file count (excluding clutter entries). Never needs the password.
pub(super) fn list(parts: &[&Path]) -> Result<Listing, Failure> {
    let mut archive = open(parts)?;
    let legacy_encoding = detect_archive_encoding(&mut archive)?;
    let mut listing = Listing::default();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(failure)?;
        let zip_name = entry
            .name()
            .map(|name| name.into_owned())
            .map_err(failure)?;
        let name = resolved_entry_name(entry.name_raw(), &zip_name, legacy_encoding);
        if clutter::is_clutter(&name) {
            continue;
        }
        if entry.is_file() && !entry.is_symlink() {
            listing.bytes = listing.bytes.saturating_add(entry.size());
            listing.files = listing.files.saturating_add(1);
        }
    }
    Ok(listing)
}

/// Lists every entry inside a ZIP/CBZ archive from the central directory without requiring a password.
pub(crate) fn list_entries_raw(parts: &[&Path]) -> Result<(Vec<ArchiveEntry>, bool), Failure> {
    let mut archive = open(parts)?;
    let legacy_encoding = detect_archive_encoding(&mut archive)?;
    let mut entries = Vec::with_capacity(archive.len());
    let mut has_encrypted = false;

    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(failure)?;
        let is_dir = entry.is_dir();
        let is_symlink = entry.is_symlink();
        let encrypted = entry.encrypted();
        let zip_name = entry
            .name()
            .map(|name| name.into_owned())
            .map_err(failure)?;
        let path = resolved_entry_name(entry.name_raw(), &zip_name, legacy_encoding);
        let size = entry.size();
        let packed_size = (!is_dir).then(|| entry.compressed_size());
        let modified_ms = entry
            .last_modified()
            .and_then(|date| {
                from_local_time(
                    date.year(),
                    u16::from(date.month()),
                    u16::from(date.day()),
                    u16::from(date.hour()),
                    u16::from(date.minute()),
                    u16::from(date.second()),
                )
            })
            .and_then(system_time_to_ms);
        let method = Some(zip_method_label(entry.compression()));
        let crc = (!is_dir).then(|| format!("{:08X}", entry.crc32()));
        if !is_dir && !is_symlink && encrypted {
            has_encrypted = true;
        }
        let entry_index = u32::try_from(index)
            .map_err(|_| Failure::Unsupported("too many archive entries".to_owned()))?;
        entries.push(ArchiveEntry {
            index: entry_index,
            path,
            size,
            is_dir,
            is_symlink,
            encrypted,
            packed_size,
            modified_ms,
            method,
            crc,
        });
    }

    Ok((entries, has_encrypted))
}

/// Lists every entry inside a ZIP/CBZ archive, verifying `password` when any file entry is encrypted.
pub(super) fn list_entries(
    parts: &[&Path],
    password: Option<&str>,
) -> Result<(Vec<ArchiveEntry>, bool), Failure> {
    let (entries, has_encrypted) = list_entries_raw(parts)?;
    let first_encrypted = entries
        .iter()
        .find(|entry| !entry.is_dir && !entry.is_symlink && entry.encrypted)
        .map(|entry| entry.index as usize);

    if let Some(encrypted_index) = first_encrypted {
        let mut archive = open(parts)?;
        let mut file = match password {
            Some(pw) => archive.by_index_decrypt(encrypted_index, pw.as_bytes()),
            None => archive.by_index(encrypted_index),
        }
        .map_err(failure)?;
        let mut probe = [0_u8; 1];
        if let Err(error) = file.read(&mut probe) {
            if password.is_some() {
                return Err(Failure::WrongPassword);
            }
            return Err(Failure::read(&error));
        }
    }
    Ok((entries, has_encrypted))
}

/// Verifies `password` against one encrypted ZIP entry without extracting it to disk.
pub(super) fn verify_password(
    parts: &[&Path],
    entry_index: u32,
    password: Option<&str>,
) -> Result<(), Failure> {
    let mut archive = open(parts)?;
    let mut file = match password {
        Some(pw) => archive.by_index_decrypt(entry_index as usize, pw.as_bytes()),
        None => archive.by_index(entry_index as usize),
    }
    .map_err(failure)?;
    let mut probe = [0_u8; 1];
    if let Err(error) = file.read(&mut probe) {
        if password.is_some() {
            return Err(Failure::WrongPassword);
        }
        return Err(Failure::read(&error));
    }
    Ok(())
}

/// Reads a single ZIP/CBZ entry's decompressed bytes into memory, bounded at `max_bytes`.
pub(super) fn read_entry(
    parts: &[&Path],
    entry_index: u32,
    password: Option<&str>,
    max_bytes: u64,
) -> Result<Vec<u8>, Failure> {
    read_bounded(parts, entry_index, password, max_bytes, false)
}

pub(crate) fn read_bounded(
    parts: &[&Path],
    entry_index: u32,
    password: Option<&str>,
    max_bytes: u64,
    prefix: bool,
) -> Result<Vec<u8>, Failure> {
    let mut archive = open(parts)?;
    let index = entry_index as usize;
    let mut file = match password {
        Some(pw) => archive.by_index_decrypt(index, pw.as_bytes()),
        None => archive.by_index(index),
    }
    .map_err(failure)?;
    if file.is_dir() || file.is_symlink() {
        return Err(Failure::Unsupported(
            "selected entry is not a regular file".to_owned(),
        ));
    }
    if !prefix && file.size() > max_bytes {
        return Err(Failure::Unsupported(format!(
            "entry exceeds {max_bytes} bytes"
        )));
    }
    let capacity = usize::try_from(file.size().min(max_bytes)).unwrap_or(0);
    let mut out = Vec::with_capacity(capacity);
    let mut limited = (&mut file).take(if prefix {
        max_bytes
    } else {
        max_bytes.saturating_add(1)
    });
    limited
        .read_to_end(&mut out)
        .map_err(|error| map_read_error(error, password.is_some()))?;
    if prefix && password.is_some() {
        std::io::copy(&mut file, &mut std::io::sink())
            .map_err(|error| map_read_error(error, true))?;
    }
    if out.len() as u64 > max_bytes {
        return Err(Failure::Unsupported(format!(
            "entry exceeds {max_bytes} bytes"
        )));
    }
    Ok(out)
}

/// Streams a single ZIP/CBZ entry directly to `dest` via a temporary `.hodoku-part` file.
pub(crate) fn extract_entry_to(
    parts: &[&Path],
    entry_index: u32,
    password: Option<&str>,
    dest: &Path,
) -> Result<u64, Failure> {
    let mut archive = open(parts)?;
    let index = entry_index as usize;
    let mut file = match password {
        Some(pw) => archive.by_index_decrypt(index, pw.as_bytes()),
        None => archive.by_index(index),
    }
    .map_err(failure)?;
    if file.is_dir() || file.is_symlink() {
        return Err(Failure::Unsupported(
            "selected entry is not a regular file".to_owned(),
        ));
    }
    let modified = file.last_modified().and_then(|date| {
        from_local_time(
            date.year(),
            u16::from(date.month()),
            u16::from(date.day()),
            u16::from(date.hour()),
            u16::from(date.minute()),
            u16::from(date.second()),
        )
    });
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|error| Failure::write(dest, &error))?;
    }
    let mut part_name = dest
        .file_name()
        .map(|name| name.to_os_string())
        .unwrap_or_default();
    part_name.push(".hodoku-part");
    let part = dest.with_file_name(part_name);
    let copied = (|| -> Result<u64, Failure> {
        let mut out = File::create(&part).map_err(|error| Failure::write(&part, &error))?;
        let written = io::copy(&mut file, &mut out)
            .map_err(|error| map_read_error(error, password.is_some()))?;
        if let Some(modified) = modified {
            let _ = out.set_modified(modified);
        }
        out.sync_all()
            .map_err(|error| Failure::write(&part, &error))?;
        Ok(written)
    })();
    match copied {
        Ok(written) => {
            fs::rename(&part, dest).map_err(|error| {
                let _ = fs::remove_file(&part);
                Failure::write(dest, &error)
            })?;
            Ok(written)
        }
        Err(error) => {
            let _ = fs::remove_file(&part);
            Err(error)
        }
    }
}

/// Unpacks only entries whose 0-based indices are in `selected_indices`.
pub(super) fn unpack_selected(
    parts: &[&Path],
    selected_indices: &HashSet<u32>,
    password: Option<&str>,
    output: &mut Output,
) -> Result<(), Failure> {
    if selected_indices.is_empty() {
        return Ok(());
    }
    let mut archive = open(parts)?;
    let legacy_encoding = detect_archive_encoding(&mut archive)?;

    for index in 0..archive.len() {
        let Ok(entry_index) = u32::try_from(index) else {
            break;
        };
        if !selected_indices.contains(&entry_index) {
            continue;
        }
        if !output.wait_ready() {
            return Err(Failure::Cancelled);
        }
        let entry = match password {
            Some(pw) => archive.by_index_decrypt(index, pw.as_bytes()),
            None => archive.by_index(index),
        };
        let mut entry = entry.map_err(failure)?;
        let zip_name = entry
            .name()
            .map(|name| name.into_owned())
            .map_err(failure)?;
        let name = resolved_entry_name(entry.name_raw(), &zip_name, legacy_encoding);

        if clutter::is_clutter(&name) {
            continue;
        }
        if entry.is_symlink() {
            output.leave_out(&name);
        } else if entry.is_dir() {
            output.directory(&name)?;
        } else {
            let modified = entry.last_modified().and_then(|date| {
                from_local_time(
                    date.year(),
                    u16::from(date.month()),
                    u16::from(date.day()),
                    u16::from(date.hour()),
                    u16::from(date.minute()),
                    u16::from(date.second()),
                )
            });
            output.file(&name, &mut entry, modified)?;
        }
    }
    Ok(())
}

fn map_read_error(error: io::Error, had_password: bool) -> Failure {
    if had_password && error.kind() == io::ErrorKind::InvalidData {
        Failure::WrongPassword
    } else {
        Failure::read(&error)
    }
}

pub(super) fn unpack_with_min_bytes(
    parts: &[&Path],
    password: Option<&str>,
    parallel_min_bytes: u64,
    output: &mut Output,
) -> Result<(), Failure> {
    unpack_with_threshold(parts, password, parallel_min_bytes, output)
}

/// Public benchmark helper exposing `parallel_min_bytes` (`None` disables parallel extraction).
pub fn benchmark_unpack(
    archive: &Path,
    dest: &Path,
    parallel_min_bytes: Option<u64>,
    cancel: &crate::cancel::CancelToken,
    pause: &crate::pause::PauseToken,
) -> Result<(), String> {
    let parts = [archive];
    let listing = list(&parts).map_err(|f| format!("{f:?}"))?;
    let mut noop = |_p: Progress| {};
    let mut output = Output::new(dest, listing.bytes, listing.files, cancel, pause, &mut noop);
    let threshold = parallel_min_bytes.unwrap_or(u64::MAX);
    unpack_with_threshold(&parts, None, threshold, &mut output).map_err(|f| format!("{f:?}"))
}

fn unpack_with_threshold(
    parts: &[&Path],
    password: Option<&str>,
    parallel_min_bytes: u64,
    output: &mut Output,
) -> Result<(), Failure> {
    let mut archive = open(parts)?;
    let legacy_encoding = detect_archive_encoding(&mut archive)?;

    // Collect candidate large file indices when parallel extraction is enabled.
    let mut large_indices: Vec<usize> = Vec::new();
    let mut has_duplicate_target = false;
    if parallel_min_bytes < u64::MAX {
        let mut seen_targets = std::collections::HashSet::new();
        for index in 0..archive.len() {
            let entry = archive.by_index_raw(index).map_err(failure)?;
            let zip_name = entry
                .name()
                .map(|name| name.into_owned())
                .map_err(failure)?;
            let name = resolved_entry_name(entry.name_raw(), &zip_name, legacy_encoding);
            if clutter::is_clutter(&name) || entry.is_symlink() || entry.is_dir() {
                continue;
            }
            if let Some(rel) = safe_relative(&name) {
                let key = rel.to_string_lossy().to_lowercase();
                if !seen_targets.insert(key) {
                    has_duplicate_target = true;
                }
                if entry.size() >= parallel_min_bytes {
                    large_indices.push(index);
                }
            }
        }
    }
    let use_parallel = !has_duplicate_target && large_indices.len() >= 2;
    let large_set: std::collections::HashSet<usize> = if use_parallel {
        large_indices.iter().copied().collect()
    } else {
        std::collections::HashSet::new()
    };

    // Unpack directories, symlinks, and small files sequentially first.
    for index in 0..archive.len() {
        if use_parallel && large_set.contains(&index) {
            continue;
        }
        if !output.wait_ready() {
            return Err(Failure::Cancelled);
        }
        let entry = match password {
            Some(pw) => archive.by_index_decrypt(index, pw.as_bytes()),
            None => archive.by_index(index),
        };
        let mut entry = entry.map_err(failure)?;
        let zip_name = entry
            .name()
            .map(|name| name.into_owned())
            .map_err(failure)?;
        let name = resolved_entry_name(entry.name_raw(), &zip_name, legacy_encoding);

        if clutter::is_clutter(&name) {
            continue;
        }
        if entry.is_symlink() {
            output.leave_out(&name);
        } else if entry.is_dir() {
            output.directory(&name)?;
        } else {
            let modified = entry.last_modified().and_then(|date| {
                from_local_time(
                    date.year(),
                    u16::from(date.month()),
                    u16::from(date.day()),
                    u16::from(date.hour()),
                    u16::from(date.minute()),
                    u16::from(date.second()),
                )
            });
            output.file(&name, &mut entry, modified)?;
        }
    }

    if !use_parallel {
        return Ok(());
    }

    // Ensure parent directories for all large entries exist before spawning workers.
    for &index in &large_indices {
        let entry = archive.by_index_raw(index).map_err(failure)?;
        let zip_name = entry
            .name()
            .map(|name| name.into_owned())
            .map_err(failure)?;
        let name = resolved_entry_name(entry.name_raw(), &zip_name, legacy_encoding);
        if let Some(rel) = safe_relative(&name) {
            let target = output.folder().join(rel);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|error| Failure::write(parent, &error))?;
            }
        }
    }
    drop(archive);

    let (base_bytes, base_files) = output.counters();
    let shared_bytes = AtomicU64::new(base_bytes);
    let shared_files = AtomicU64::new(base_files);
    let next_work = AtomicU64::new(0);
    let aborted = AtomicBool::new(false);
    let first_error: Mutex<Option<Failure>> = Mutex::new(None);

    let workers = std::thread::available_parallelism()
        .map_or(2, std::num::NonZeroUsize::get)
        .clamp(1, MAX_PARALLEL_WORKERS)
        .min(large_indices.len());

    let dest_root = output.folder().to_path_buf();
    let cancel = output.cancel_token().clone();
    let pause = output.pause_token().clone();

    let record_error = |err: Failure| {
        aborted.store(true, Ordering::SeqCst);
        let mut slot = first_error
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(err);
        }
    };

    thread::scope(|scope| {
        let (done_tx, done_rx) = mpsc::channel::<()>();
        for _ in 0..workers {
            let worker_tx = done_tx.clone();
            let dest_root = &dest_root;
            let cancel = &cancel;
            let pause = &pause;
            let shared_bytes = &shared_bytes;
            let shared_files = &shared_files;
            let next_work = &next_work;
            let aborted = &aborted;
            let record_error = &record_error;
            let large_indices = &large_indices;
            scope.spawn(move || {
                let _done = worker_tx;
                let mut local_archive = match open(parts) {
                    Ok(archive) => archive,
                    Err(err) => {
                        record_error(err);
                        return;
                    }
                };
                let mut buffer = vec![0_u8; PARALLEL_BUFFER_SIZE];
                loop {
                    if aborted.load(Ordering::SeqCst) || !pause.wait_if_paused(cancel) {
                        if cancel.is_cancelled() {
                            record_error(Failure::Cancelled);
                        }
                        return;
                    }
                    let pos = next_work.fetch_add(1, Ordering::Relaxed) as usize;
                    let Some(&index) = large_indices.get(pos) else {
                        return;
                    };
                    let entry_res = match password {
                        Some(pw) => local_archive.by_index_decrypt(index, pw.as_bytes()),
                        None => local_archive.by_index(index),
                    };
                    let mut entry = match entry_res {
                        Ok(e) => e,
                        Err(err) => {
                            record_error(failure(err));
                            return;
                        }
                    };
                    let zip_name = match entry.name() {
                        Ok(n) => n.into_owned(),
                        Err(err) => {
                            record_error(failure(err));
                            return;
                        }
                    };
                    let name = resolved_entry_name(entry.name_raw(), &zip_name, legacy_encoding);
                    let Some(rel) = safe_relative(&name) else {
                        continue;
                    };
                    let target_path = dest_root.join(rel);
                    let file = match File::create(&target_path) {
                        Ok(f) => f,
                        Err(err) => {
                            record_error(Failure::write(&target_path, &err));
                            return;
                        }
                    };
                    let mut writer = io::BufWriter::with_capacity(PARALLEL_BUFFER_SIZE, file);
                    loop {
                        if aborted.load(Ordering::SeqCst) || !pause.wait_if_paused(cancel) {
                            drop(writer);
                            let _ = fs::remove_file(&target_path);
                            if cancel.is_cancelled() {
                                record_error(Failure::Cancelled);
                            }
                            return;
                        }
                        let read = match entry.read(&mut buffer) {
                            Ok(0) => break,
                            Ok(n) => n,
                            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                            Err(err) => {
                                drop(writer);
                                let _ = fs::remove_file(&target_path);
                                record_error(map_read_error(err, password.is_some()));
                                return;
                            }
                        };
                        if let Err(err) = writer.write_all(&buffer[..read]) {
                            drop(writer);
                            let _ = fs::remove_file(&target_path);
                            record_error(Failure::write(&target_path, &err));
                            return;
                        }
                        shared_bytes.fetch_add(read as u64, Ordering::Relaxed);
                    }
                    let file = match writer.into_inner() {
                        Ok(f) => f,
                        Err(err) => {
                            let _ = fs::remove_file(&target_path);
                            record_error(Failure::write(&target_path, err.error()));
                            return;
                        }
                    };
                    if let Some(modified) = entry.last_modified().and_then(|date| {
                        from_local_time(
                            date.year(),
                            u16::from(date.month()),
                            u16::from(date.day()),
                            u16::from(date.hour()),
                            u16::from(date.minute()),
                            u16::from(date.second()),
                        )
                    }) {
                        let _ = file.set_modified(modified);
                    }
                    shared_files.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
        drop(done_tx);

        loop {
            match done_rx.recv_timeout(PROGRESS_POLL_INTERVAL) {
                Ok(()) => {}
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    output.set_counters(
                        shared_bytes.load(Ordering::Relaxed),
                        shared_files.load(Ordering::Relaxed),
                    );
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });

    if let Some(err) = first_error
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        return Err(err);
    }

    output.set_counters(
        shared_bytes.load(Ordering::Relaxed),
        shared_files.load(Ordering::Relaxed),
    );
    Ok(())
}

fn zip_method_label(method: zip::CompressionMethod) -> String {
    use zip::CompressionMethod;
    match method {
        CompressionMethod::Stored => "Store".to_owned(),
        CompressionMethod::Deflated => "Deflate".to_owned(),
        CompressionMethod::Deflate64 => "Deflate64".to_owned(),
        CompressionMethod::Bzip2 => "BZip2".to_owned(),
        CompressionMethod::Aes => "AES".to_owned(),
        CompressionMethod::Lzma => "LZMA".to_owned(),
        CompressionMethod::Xz => "XZ".to_owned(),
        CompressionMethod::Ppmd => "PPMd".to_owned(),
        other => other.to_string(),
    }
}

fn failure(error: ZipError) -> Failure {
    match error {
        ZipError::InvalidPassword => Failure::WrongPassword,
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => Failure::NeedsPassword,
        ZipError::UnsupportedArchive(detail) => Failure::Unsupported(detail.to_owned()),
        ZipError::CompressionMethodNotSupported(method) => {
            Failure::Unsupported(format!("compression method {method}"))
        }
        ZipError::Io(error) => Failure::read(&error),
        other => Failure::Damaged(other.to_string()),
    }
}
