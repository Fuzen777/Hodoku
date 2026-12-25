//! ZIP and CBZ archive reader via the `zip` crate, with Shift-JIS filename detection,
//! OS clutter filtering, pause/cancel support, and byte + file progress reporting.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use encoding_rs::Encoding;
use zip::ZipArchive;
use zip::result::ZipError;

use super::clutter;
use super::encoding::{decode_zip_name, detect_zip_encoding};
use super::files::{Output, from_local_time};
use super::joined::Joined;
use super::{ArchiveEntry, Failure, Listing};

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

/// Lists every entry inside a ZIP/CBZ archive, verifying `password` when any file entry is encrypted.
pub(super) fn list_entries(
    parts: &[&Path],
    password: Option<&str>,
) -> Result<Vec<ArchiveEntry>, Failure> {
    let mut archive = open(parts)?;
    let legacy_encoding = detect_archive_encoding(&mut archive)?;
    let mut entries = Vec::with_capacity(archive.len());
    let mut first_encrypted: Option<usize> = None;

    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(failure)?;
        let is_dir = entry.is_dir();
        let is_symlink = entry.is_symlink();
        let zip_name = entry
            .name()
            .map(|name| name.into_owned())
            .map_err(failure)?;
        let path = resolved_entry_name(entry.name_raw(), &zip_name, legacy_encoding);
        let size = entry.size();
        if !is_dir && !is_symlink && first_encrypted.is_none() && entry.encrypted() {
            first_encrypted = Some(index);
        }
        let entry_index = u32::try_from(index)
            .map_err(|_| Failure::Unsupported("too many archive entries".to_owned()))?;
        entries.push(ArchiveEntry {
            index: entry_index,
            path,
            size,
            is_dir,
            is_symlink,
        });
    }

    if let Some(encrypted_index) = first_encrypted {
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
    Ok(entries)
}

/// Reads a single ZIP/CBZ entry's decompressed bytes into memory, bounded at `max_bytes`.
pub(super) fn read_entry(
    parts: &[&Path],
    entry_index: u32,
    password: Option<&str>,
    max_bytes: u64,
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
    if file.size() > max_bytes {
        return Err(Failure::Unsupported(format!(
            "entry exceeds {max_bytes} bytes"
        )));
    }
    let capacity = usize::try_from(file.size().min(max_bytes)).unwrap_or(0);
    let mut out = Vec::with_capacity(capacity);
    let mut limited = (&mut file).take(max_bytes.saturating_add(1));
    limited
        .read_to_end(&mut out)
        .map_err(|error| map_read_error(error, password.is_some()))?;
    if out.len() as u64 > max_bytes {
        return Err(Failure::Unsupported(format!(
            "entry exceeds {max_bytes} bytes"
        )));
    }
    Ok(out)
}

/// Streams a single ZIP/CBZ entry directly to `dest` via a temporary `.part` file.
pub(super) fn extract_entry_to(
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
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|error| Failure::write(dest, &error))?;
    }
    let part = dest.with_extension("part");
    let copied = (|| -> Result<u64, Failure> {
        let mut out = File::create(&part).map_err(|error| Failure::write(&part, &error))?;
        let written = io::copy(&mut file, &mut out)
            .map_err(|error| map_read_error(error, password.is_some()))?;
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

fn map_read_error(error: io::Error, had_password: bool) -> Failure {
    if had_password && error.kind() == io::ErrorKind::InvalidData {
        Failure::WrongPassword
    } else {
        Failure::read(&error)
    }
}

pub(super) fn unpack(
    parts: &[&Path],
    password: Option<&str>,
    output: &mut Output,
) -> Result<(), Failure> {
    let mut archive = open(parts)?;
    let legacy_encoding = detect_archive_encoding(&mut archive)?;

    for index in 0..archive.len() {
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
