//! Archive listing and extraction via the bundled `7z.exe` (7z, tar + compressed variants,
//! iso, cab, wim, spanned zips, etc.).

use std::fs;
use std::path::{Path, PathBuf};

use super::clutter::{self, SEVENZ_CLUTTER_EXCLUDES};
use super::files;
use super::{ArchiveEntry, Failure, Listing, Progress};
use crate::cancel::CancelToken;
use crate::pause::PauseToken;
use crate::process::{self, OutputLine, ProgramCommand, RunError};
use crate::sevenz_bin;

/// Resolves `7z.exe` or returns an `Unsupported` failure explaining why.
pub(super) fn resolve_exe(override_path: Option<&Path>) -> Result<PathBuf, Failure> {
    sevenz_bin::find_7z(override_path)
        .ok_or_else(|| Failure::Unsupported("7-Zip (7z.exe) wasn't found".to_owned()))
}

/// Lists archive entries using `7z l -ba -slt -sccUTF-8`.
pub(crate) fn list_entries(
    archive: &Path,
    password: Option<&str>,
    seven_zip_path: Option<&Path>,
    cancel: &CancelToken,
) -> Result<(Vec<ArchiveEntry>, bool), Failure> {
    let exe = resolve_exe(seven_zip_path)?;
    let command = ProgramCommand::new(exe).args([
        "l",
        "-ba",
        "-slt",
        "-sccUTF-8",
        &format!("-p{}", password.unwrap_or("")),
    ]);
    let command = command.arg(archive);
    let output = process::run_collecting(&command, cancel, None).map_err(map_run_error)?;
    let stdout = output.stdout_text();
    let stderr = output.stderr_text();
    let code = output.status.code().unwrap_or(-1);
    if code != 0 {
        return Err(classify_7z_output(
            &stdout,
            &stderr,
            code,
            password.is_some(),
        ));
    }
    let (entries, has_encrypted) = parse_slt_entries(&stdout);
    Ok((entries, has_encrypted))
}

/// Computes total unpacked bytes and file count (excluding clutter entries).
/// Returns `Failure::NeedsPassword` immediately if entries are encrypted and no password was given.
pub(super) fn list(
    archive: &Path,
    password: Option<&str>,
    seven_zip_path: Option<&Path>,
    cancel: &CancelToken,
) -> Result<Listing, Failure> {
    let (entries, has_encrypted) = list_entries(archive, password, seven_zip_path, cancel)?;
    if has_encrypted && password.is_none() {
        return Err(Failure::NeedsPassword);
    }
    let mut listing = Listing::default();
    for entry in entries {
        if clutter::is_clutter(&entry.path) {
            continue;
        }
        if !entry.is_dir && !entry.is_symlink {
            listing.bytes = listing.bytes.saturating_add(entry.size);
            listing.files = listing.files.saturating_add(1);
        }
    }
    Ok(listing)
}

/// Parameters for a 7-Zip extraction run.
pub(crate) struct UnpackArgs<'a> {
    pub(crate) archive: &'a Path,
    pub(crate) password: Option<&'a str>,
    pub(crate) seven_zip_path: Option<&'a Path>,
    pub(crate) work_folder: &'a Path,
    pub(crate) listing: Listing,
    pub(crate) cancel: &'a CancelToken,
    pub(crate) pause: &'a PauseToken,
}

/// Extracts `args.archive` into `args.work_folder` using 7-Zip, streaming live byte & file progress.
pub(super) fn unpack(
    args: UnpackArgs<'_>,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    let UnpackArgs {
        archive,
        password,
        seven_zip_path,
        work_folder,
        listing,
        cancel,
        pause,
    } = args;
    let exe = resolve_exe(seven_zip_path)?;
    let out_switch = format!("-o{}", work_folder.display());
    let mut command = ProgramCommand::new(exe).args([
        "x",
        "-bb1",
        "-bsp1",
        "-sccUTF-8",
        "-y",
        &format!("-p{}", password.unwrap_or("")),
    ]);
    command = command.args(SEVENZ_CLUTTER_EXCLUDES);
    command = command.arg(out_switch).arg(archive);

    run_streaming_extract(
        &command,
        password.is_some(),
        listing,
        cancel,
        pause,
        progress,
    )?;
    files::strip_clutter_in_dir(work_folder);
    Ok(())
}

struct TempListFileGuard(PathBuf);

impl Drop for TempListFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Extracts only the named archive-relative paths into `args.work_folder` using a UTF-8 `@listfile`
/// so long selections and Unicode filenames never hit Windows command-line limits.
pub(crate) fn unpack_selected(
    args: UnpackArgs<'_>,
    entry_paths: &[String],
    progress: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    if entry_paths.is_empty() {
        return Ok(());
    }
    let UnpackArgs {
        archive,
        password,
        seven_zip_path,
        work_folder,
        listing,
        cancel,
        pause,
    } = args;
    let exe = resolve_exe(seven_zip_path)?;
    fs::create_dir_all(work_folder).map_err(|error| Failure::write(work_folder, &error))?;

    let mut list_name = work_folder
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    list_name.push(".hodoku-list.txt");
    let list_path = work_folder.with_file_name(list_name);
    let list_contents = entry_paths
        .iter()
        .map(|p| p.replace('\\', "/"))
        .collect::<Vec<_>>()
        .join("\r\n");
    fs::write(&list_path, format!("{list_contents}\r\n"))
        .map_err(|error| Failure::write(&list_path, &error))?;
    let _list_guard = TempListFileGuard(list_path.clone());

    let out_switch = format!("-o{}", work_folder.display());
    let list_arg = format!("@{}", list_path.display());
    let command = ProgramCommand::new(exe)
        .args([
            "x",
            "-bb1",
            "-bsp1",
            "-sccUTF-8",
            "-scsUTF-8",
            "-y",
            &format!("-p{}", password.unwrap_or("")),
        ])
        .arg(out_switch)
        .arg(archive)
        .arg(list_arg);

    run_streaming_extract(
        &command,
        password.is_some(),
        listing,
        cancel,
        pause,
        progress,
    )?;
    files::strip_clutter_in_dir(work_folder);
    Ok(())
}

fn run_streaming_extract(
    command: &ProgramCommand,
    had_password: bool,
    listing: Listing,
    cancel: &CancelToken,
    pause: &PauseToken,
    progress: &mut dyn FnMut(Progress),
) -> Result<(), Failure> {
    let mut stderr_lines = Vec::new();
    let mut stdout_errors = Vec::new();
    let mut files_done = 0_u64;
    let mut bytes_done = 0_u64;

    let status = process::run_streaming(command, cancel, pause, None, |line| match line {
        OutputLine::Stdout(text) => {
            let trimmed = text.trim();
            if let Some(pct) = parse_percent(trimmed) {
                let estimated = ((listing.bytes as u128) * u128::from(pct) / 100) as u64;
                if estimated > bytes_done {
                    bytes_done = estimated.min(listing.bytes);
                    progress(Progress {
                        bytes_done,
                        bytes_total: listing.bytes,
                        files_done: files_done.min(listing.files),
                        files_total: listing.files,
                    });
                }
            } else if trimmed.starts_with("- ") {
                files_done = files_done.saturating_add(1);
                progress(Progress {
                    bytes_done: bytes_done.min(listing.bytes),
                    bytes_total: listing.bytes,
                    files_done: files_done.min(listing.files),
                    files_total: listing.files,
                });
            } else if !trimmed.is_empty() {
                stdout_errors.push(trimmed.to_owned());
            }
        }
        OutputLine::Stderr(text) => {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                stderr_lines.push(trimmed.to_owned());
            }
        }
    })
    .map_err(map_run_error)?;

    let code = status.code().unwrap_or(-1);
    if code != 0 {
        return Err(classify_7z_output(
            &stdout_errors.join("\n"),
            &stderr_lines.join("\n"),
            code,
            had_password,
        ));
    }

    progress(Progress {
        bytes_done: listing.bytes,
        bytes_total: listing.bytes,
        files_done: listing.files,
        files_total: listing.files,
    });
    Ok(())
}

/// Tests a single archive entry against `password` without writing files to disk.
pub(super) fn test_entry(
    archive: &Path,
    entry_path: &str,
    password: Option<&str>,
    seven_zip_path: Option<&Path>,
    cancel: &CancelToken,
) -> Result<(), Failure> {
    let exe = resolve_exe(seven_zip_path)?;
    let command = ProgramCommand::new(exe)
        .args(["t", "-sccUTF-8", &format!("-p{}", password.unwrap_or(""))])
        .arg(archive)
        .arg("--")
        .arg(entry_path);

    let output = process::run_collecting(&command, cancel, None).map_err(map_run_error)?;
    let code = output.status.code().unwrap_or(-1);
    if code != 0 {
        return Err(classify_7z_output(
            &output.stdout_text(),
            &output.stderr_text(),
            code,
            password.is_some(),
        ));
    }
    Ok(())
}

/// Extracts named archive-relative paths into `dest` (reused by archive browsing in HODO-009).
pub(super) fn extract_entries_to(
    archive: &Path,
    entry_paths: &[String],
    password: Option<&str>,
    seven_zip_path: Option<&Path>,
    dest: &Path,
    cancel: &CancelToken,
) -> Result<(), Failure> {
    if entry_paths.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(dest).map_err(|error| Failure::write(dest, &error))?;
    let exe = resolve_exe(seven_zip_path)?;
    let mut command = ProgramCommand::new(exe).args([
        "x",
        "-sccUTF-8",
        "-y",
        &format!("-p{}", password.unwrap_or("")),
    ]);
    command = command
        .arg(format!("-o{}", dest.display()))
        .arg(archive)
        .arg("--")
        .args(entry_paths);

    let output = process::run_collecting(&command, cancel, None).map_err(map_run_error)?;
    let code = output.status.code().unwrap_or(-1);
    if code != 0 {
        return Err(classify_7z_output(
            &output.stdout_text(),
            &output.stderr_text(),
            code,
            password.is_some(),
        ));
    }
    Ok(())
}

fn map_run_error(error: RunError) -> Failure {
    match error {
        RunError::Cancelled => Failure::Cancelled,
        RunError::Start { source, .. } => {
            Failure::Unsupported(format!("couldn't start 7-Zip: {source}"))
        }
        RunError::TimedOut => Failure::Damaged("7-Zip timed out".to_owned()),
        RunError::Wait(source) => Failure::Damaged(format!("7-Zip failed: {source}")),
    }
}

/// Parses `7z l -ba -slt` output into structured entries plus whether any entry is encrypted.
pub(super) fn parse_slt_entries(output: &str) -> (Vec<ArchiveEntry>, bool) {
    let mut entries = Vec::new();
    let mut has_encrypted = false;

    let mut path: Option<String> = None;
    let mut size: u64 = 0;
    let mut is_dir = false;
    let mut is_symlink = false;
    let mut encrypted = false;

    let flush = |entries: &mut Vec<ArchiveEntry>,
                 has_encrypted: &mut bool,
                 path: &mut Option<String>,
                 size: &mut u64,
                 is_dir: &mut bool,
                 is_symlink: &mut bool,
                 encrypted: &mut bool| {
        if let Some(entry_path) = path.take() {
            if *encrypted {
                *has_encrypted = true;
            }
            let index = entries.len() as u32;
            entries.push(ArchiveEntry {
                index,
                path: entry_path,
                size: *size,
                is_dir: *is_dir,
                is_symlink: *is_symlink,
                encrypted: *encrypted,
            });
        }
        *size = 0;
        *is_dir = false;
        *is_symlink = false;
        *encrypted = false;
    };

    for raw_line in output.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            flush(
                &mut entries,
                &mut has_encrypted,
                &mut path,
                &mut size,
                &mut is_dir,
                &mut is_symlink,
                &mut encrypted,
            );
            continue;
        }
        if let Some(val) = line.strip_prefix("Path = ") {
            if path.is_some() {
                flush(
                    &mut entries,
                    &mut has_encrypted,
                    &mut path,
                    &mut size,
                    &mut is_dir,
                    &mut is_symlink,
                    &mut encrypted,
                );
            }
            path = Some(val.replace('\\', "/"));
        } else if path.is_some() {
            if let Some(val) = line.strip_prefix("Size = ") {
                if let Ok(parsed) = val.trim().parse::<u64>() {
                    size = parsed;
                }
            } else if line.trim() == "Folder = +" {
                is_dir = true;
            } else if let Some(val) = line.strip_prefix("Attributes = ") {
                let first_token = val.split(' ').next().unwrap_or_default();
                if first_token.contains('D') {
                    is_dir = true;
                }
            } else if line.trim() == "Encrypted = +" {
                encrypted = true;
            } else if let Some(val) = line.strip_prefix("Symbolic Link = ")
                && !val.trim().is_empty()
            {
                is_symlink = true;
            }
        }
    }

    flush(
        &mut entries,
        &mut has_encrypted,
        &mut path,
        &mut size,
        &mut is_dir,
        &mut is_symlink,
        &mut encrypted,
    );

    (entries, has_encrypted)
}

/// Extracts a percentage (`0..=100`) from a 7-Zip `-bsp1` progress line (e.g. `" 42% 3 - file.bin"`).
pub(super) fn parse_percent(line: &str) -> Option<u8> {
    let trimmed = line.trim_start();
    let pct_pos = trimmed.find('%')?;
    let digits = trimmed[..pct_pos].trim();
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: u8 = digits.parse().ok()?;
    (value <= 100).then_some(value)
}

/// Classifies 7-Zip's English output and exit code into a structured `Failure`.
pub(super) fn classify_7z_output(
    stdout: &str,
    stderr: &str,
    returncode: i32,
    had_password: bool,
) -> Failure {
    let combined = format!("{stdout}\n{stderr}").to_lowercase();
    let detail = {
        let err = stderr.trim();
        if !err.is_empty() {
            err.to_owned()
        } else {
            stdout.trim().to_owned()
        }
    };

    if combined.contains("wrong password")
        || combined.contains("break signaled")
        || combined.contains("can not open encrypted archive")
        || combined.contains("cannot open encrypted archive")
    {
        return if had_password {
            Failure::WrongPassword
        } else {
            Failure::NeedsPassword
        };
    }
    if combined.contains("there is not enough space") {
        return Failure::Write {
            path: "destination".to_owned(),
            detail: if detail.is_empty() {
                "not enough disk space".to_owned()
            } else {
                detail
            },
        };
    }
    if combined.contains("missing volume") {
        return Failure::Missing(if detail.is_empty() {
            "next archive volume".to_owned()
        } else {
            detail
        });
    }
    if combined.contains("unsupported method") {
        return Failure::Unsupported(if detail.is_empty() {
            "unsupported compression method".to_owned()
        } else {
            detail
        });
    }
    if combined.contains("data error")
        || combined.contains("crc failed")
        || combined.contains("headers error")
        || combined.contains("is not archive")
        || combined.contains("cannot open the file as")
    {
        return Failure::Damaged(if detail.is_empty() {
            "the archive is damaged or unreadable".to_owned()
        } else {
            detail
        });
    }
    if combined.contains("access is denied") || combined.contains("cannot create folder") {
        return Failure::Write {
            path: "destination".to_owned(),
            detail: if detail.is_empty() {
                "access denied".to_owned()
            } else {
                detail
            },
        };
    }
    if combined.contains("cannot open file") || combined.contains("the system cannot find") {
        return Failure::Missing(if detail.is_empty() {
            "archive file".to_owned()
        } else {
            detail
        });
    }
    Failure::Damaged(if detail.is_empty() {
        format!("7-Zip failed with exit code {returncode}")
    } else {
        detail
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slt_blocks() {
        let sample = "\
Path = folder
Size = 0
Folder = +
Attributes = D

Path = folder\\hello.txt
Size = 1234
Folder = -
Encrypted = +
Attributes = A

Path = link
Size = 5
Symbolic Link = target
";
        let (entries, has_encrypted) = parse_slt_entries(sample);
        assert!(has_encrypted);
        assert_eq!(entries.len(), 3);
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].path, "folder/hello.txt");
        assert_eq!(entries[1].size, 1234);
        assert!(!entries[1].is_dir);
        assert!(entries[2].is_symlink);
    }

    #[test]
    fn parses_bsp1_percentages() {
        assert_eq!(parse_percent(" 42% 3 - album/track.mp3"), Some(42));
        assert_eq!(parse_percent("100%"), Some(100));
        assert_eq!(parse_percent("0%"), Some(0));
        assert_eq!(parse_percent("- folder/file.txt"), None);
        assert_eq!(parse_percent("101%"), None);
    }

    #[test]
    fn classifies_common_7z_errors() {
        assert_eq!(
            classify_7z_output("", "Wrong password", 2, false),
            Failure::NeedsPassword
        );
        assert_eq!(
            classify_7z_output("", "Wrong password", 2, true),
            Failure::WrongPassword
        );
        assert_eq!(
            classify_7z_output(
                "",
                "Can not open encrypted archive. Wrong password?",
                2,
                false
            ),
            Failure::NeedsPassword
        );
        assert!(matches!(
            classify_7z_output("", "ERROR: Missing volume : test.7z.002", 2, false),
            Failure::Missing(_)
        ));
        assert!(matches!(
            classify_7z_output("", "Unsupported Method : BCJ2", 2, false),
            Failure::Unsupported(_)
        ));
        assert!(matches!(
            classify_7z_output("", "Data Error : a.bin", 2, false),
            Failure::Damaged(_)
        ));
    }
}
