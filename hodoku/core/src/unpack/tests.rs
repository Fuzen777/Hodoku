//! Tests for the shared unpacking engine (ZIP, RAR, 7-Zip, compressed tarballs, conflicts,
//! Shift-JIS filenames, clutter skipping, safety checks, disk space, pause, and cancel).

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use encoding_rs::SHIFT_JIS;
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipWriter};

use super::*;
use crate::room::DriveSpace;
use crate::sevenz_bin;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/archives/");

struct Disk(Option<u64>);

impl DiskSpace for Disk {
    fn free(&self, _folder: &Path) -> Option<DriveSpace> {
        self.0.map(|free| DriveSpace {
            drive: "D:".to_owned(),
            free,
        })
    }
}

const ROOMY: Disk = Disk(None);

#[test]
fn placement_preserves_single_matching_folder_without_double_wrapping() {
    use UnpackPlace::{ArchiveFolder, InPlace, Smart};
    for (place, destination, input, expected) in [
        (ArchiveFolder, "Out", "Game/a.txt", "Game/a.txt"),
        (ArchiveFolder, "Out", "game/a.txt", "game/a.txt"),
        (ArchiveFolder, "Out", "Data/a.txt", "Game/Data/a.txt"),
        (ArchiveFolder, "Out", "Game", "Game/Game"),
        (ArchiveFolder, "Out", "a.txt", "Game/a.txt"),
        (Smart, "Out", "a.txt", "a.txt"),
        (Smart, "Out", "Data/a.txt", "Data/a.txt"),
        (Smart, "Game", "Game/a.txt", "a.txt"),
        (InPlace, "Game", "Game/a.txt", "Game/a.txt"),
    ] {
        let temp = TempDir::new().unwrap();
        let work = temp.path().join("work");
        let output = temp.path().join(destination);
        fs::create_dir_all(work.join(input).parent().unwrap()).unwrap();
        fs::create_dir(&output).unwrap();
        fs::write(work.join(input), b"sample").unwrap();
        files::put_beside(
            &work,
            &output,
            "Game",
            place,
            &mut |_| panic!("unexpected conflict"),
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(fs::read(output.join(expected)).unwrap(), b"sample");
        assert!(!work.exists());
    }
}

#[test]
fn integrity_checks_passwords_and_missing_parts_without_output() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("locked.zip");
    make_zip(&path, &[("secret.txt", b"sample")], Some("correct"));
    let set = ArchiveSet::from_path(&path).unwrap();
    let verify = |set: &ArchiveSet, passwords: &[String]| {
        test_archive(
            set,
            passwords,
            None,
            &CancelToken::new(),
            &PauseToken::new(),
            &mut |_| {},
        )
    };
    assert!(matches!(
        verify(&set, &[]),
        Err(UnpackError::Problem(UnpackProblem::NeedsPassword))
    ));
    assert!(matches!(
        verify(&set, &["wrong".into()]),
        Err(UnpackError::Problem(UnpackProblem::WrongPassword { .. }))
    ));
    assert_eq!(verify(&set, &["correct".into()]).unwrap().file_count, 1);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    fs::write(&path, b"broken zip").unwrap();
    assert!(matches!(
        verify(&set, &[]),
        Err(UnpackError::Problem(UnpackProblem::Damaged { .. }))
    ));
    let split = touch(dir.path(), &["Game.7z.001", "Game.7z.003"]);
    assert!(matches!(
        verify(&the_set(&split), &[]),
        Err(UnpackError::Problem(UnpackProblem::MissingPart { .. }))
    ));
}

fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x2545_F491_u32;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect()
}

fn touch(folder: &Path, names: &[&str]) -> Vec<PathBuf> {
    names
        .iter()
        .map(|name| {
            let path = folder.join(name);
            File::create(&path).unwrap();
            path
        })
        .collect()
}

fn fixture(name: &str, folder: &Path, as_name: &str) -> PathBuf {
    let path = folder.join(as_name);
    fs::copy(format!("{FIXTURES}{name}"), &path).unwrap();
    path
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
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let options = match password {
            Some(pw) => options.with_aes_encryption(AesMode::Aes256, pw),
            None => options,
        };
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap();
}

/// Writes a minimal uncompressed (stored) ZIP file with raw non-UTF-8 entry name bytes (UTF-8 flag
/// cleared), simulating a legacy Japanese Shift-JIS archive.
fn make_raw_name_zip(path: &Path, raw_name: &[u8], data: &[u8]) {
    let crc = crc32_simple(data);
    let len = data.len() as u32;
    let name_len = raw_name.len() as u16;
    let mut buf = Vec::new();

    // Local file header.
    buf.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
    buf.extend_from_slice(&20_u16.to_le_bytes()); // version needed
    buf.extend_from_slice(&0_u16.to_le_bytes()); // flags (UTF-8 bit 11 is OFF)
    buf.extend_from_slice(&0_u16.to_le_bytes()); // method: stored
    buf.extend_from_slice(&0_u16.to_le_bytes()); // mod time
    buf.extend_from_slice(&0_u16.to_le_bytes()); // mod date
    buf.extend_from_slice(&crc.to_le_bytes());
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(&name_len.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes()); // extra len
    buf.extend_from_slice(raw_name);
    buf.extend_from_slice(data);

    let cd_offset = buf.len() as u32;
    // Central directory header.
    buf.extend_from_slice(&0x0201_4b50_u32.to_le_bytes());
    buf.extend_from_slice(&20_u16.to_le_bytes()); // version made by
    buf.extend_from_slice(&20_u16.to_le_bytes()); // version needed
    buf.extend_from_slice(&0_u16.to_le_bytes()); // flags
    buf.extend_from_slice(&0_u16.to_le_bytes()); // method
    buf.extend_from_slice(&0_u16.to_le_bytes()); // mod time
    buf.extend_from_slice(&0_u16.to_le_bytes()); // mod date
    buf.extend_from_slice(&crc.to_le_bytes());
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(&len.to_le_bytes());
    buf.extend_from_slice(&name_len.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes()); // extra len
    buf.extend_from_slice(&0_u16.to_le_bytes()); // comment len
    buf.extend_from_slice(&0_u16.to_le_bytes()); // disk start
    buf.extend_from_slice(&0_u16.to_le_bytes()); // internal attrs
    buf.extend_from_slice(&0_u32.to_le_bytes()); // external attrs
    buf.extend_from_slice(&0_u32.to_le_bytes()); // local header offset
    buf.extend_from_slice(raw_name);

    let cd_size = (buf.len() as u32) - cd_offset;
    // End of central directory.
    buf.extend_from_slice(&0x0605_4b50_u32.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes());
    buf.extend_from_slice(&1_u16.to_le_bytes());
    buf.extend_from_slice(&1_u16.to_le_bytes());
    buf.extend_from_slice(&cd_size.to_le_bytes());
    buf.extend_from_slice(&cd_offset.to_le_bytes());
    buf.extend_from_slice(&0_u16.to_le_bytes());

    fs::write(path, buf).unwrap();
}

fn crc32_simple(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn run_7z_create(args: &[&str], work_dir: &Path) {
    let exe = sevenz_bin::find_7z(None).expect("bundled 7z.exe missing");
    let status = Command::new(exe)
        .args(args)
        .current_dir(work_dir)
        .status()
        .unwrap();
    assert!(status.success(), "7z failed with {status}");
}

fn make_7z_with_cli(
    archive: &Path,
    entries: &[(&str, &[u8])],
    password: Option<&str>,
    hide_names: bool,
    extra_args: &[&str],
) {
    let staging = TempDir::new().unwrap();
    for (name, data) in entries {
        let dest = staging.path().join(name);
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(dest, data).unwrap();
    }
    let out_str = archive.to_string_lossy().into_owned();
    let mut args = vec!["a", "-y"];
    args.extend(extra_args);
    let pw_arg;
    if let Some(pw) = password {
        pw_arg = format!("-p{pw}");
        args.push(&pw_arg);
        if hide_names {
            args.push("-mhe=on");
        }
    }
    args.push(&out_str);
    args.push("*");
    run_7z_create(&args, staging.path());
}

fn cut(archive: &Path, size: usize) -> Vec<PathBuf> {
    let bytes = fs::read(archive).unwrap();
    fs::remove_file(archive).unwrap();
    bytes
        .chunks(size)
        .enumerate()
        .map(|(index, piece)| {
            let path = PathBuf::from(format!("{}.{:03}", archive.display(), index + 1));
            fs::write(&path, piece).unwrap();
            path
        })
        .collect()
}

fn the_set(files: &[PathBuf]) -> ArchiveSet {
    let mut sets = sets_among(files);
    assert_eq!(sets.len(), 1, "{sets:?}");
    sets.remove(0)
}

fn keep_both(_: &Conflict) -> Option<ConflictResolution> {
    Some(ConflictResolution {
        action: ConflictAction::KeepBoth,
        apply_to_all: false,
    })
}

fn run(set: &ArchiveSet, passwords: &[&str], folder: &Path) -> Result<Unpacked, UnpackError> {
    run_with(
        set,
        passwords,
        folder,
        UnpackPlace::Smart,
        &ROOMY,
        &CancelToken::new(),
        &mut keep_both,
    )
}

fn run_with(
    set: &ArchiveSet,
    passwords: &[&str],
    folder: &Path,
    place: UnpackPlace,
    disks: &dyn DiskSpace,
    cancel: &CancelToken,
    on_conflict: &mut dyn FnMut(&Conflict) -> Option<ConflictResolution>,
) -> Result<Unpacked, UnpackError> {
    let passwords: Vec<String> = passwords.iter().map(|&s| s.to_owned()).collect();
    let work_folder = temp_work_folder_in(folder);
    unpack(
        &Request {
            set,
            passwords: &passwords,
            place,
            target_folder: None,
            work_folder: &work_folder,
            disks,
            cancel,
            pause: &PauseToken::new(),
            seven_zip_path: None,
            allow_parallel_zip: true,
            work_ledger: None,
        },
        &mut |_| {},
        on_conflict,
    )
}

fn tree(folder: &Path) -> Vec<String> {
    let mut found: Vec<String> = files::files_under(folder)
        .iter()
        .map(|path| {
            path.strip_prefix(folder)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/")
        })
        .filter(|path| !path.starts_with(".hodoku-work-"))
        .collect();
    found.sort();
    found
}

fn problem_of(result: Result<Unpacked, UnpackError>) -> UnpackProblem {
    match result {
        Err(UnpackError::Problem(problem)) => problem,
        other => panic!("expected problem, got {other:?}"),
    }
}

#[test]
fn detects_supported_and_refuses_non_archives() {
    for good in [
        "a.zip",
        "a.cbz",
        "a.rar",
        "a.cbr",
        "a.7z",
        "a.tar",
        "a.tar.gz",
        "a.tgz",
        "a.tar.bz2",
        "a.tar.xz",
        "a.tar.zst",
        "a.iso",
        "a.cab",
        "a.part1.rar",
        "a.r00",
        "a.7z.001",
        "a.zip.001",
    ] {
        assert!(is_supported_archive_path(Path::new(good)), "{good}");
    }
    for bad in [
        "setup.exe",
        "lib.dll",
        "app.msi",
        "doc.docx",
        "sheet.xlsx",
        "deck.pptx",
        "book.epub",
        "app.jar",
        "app.apk",
        "addon.xpi",
        "notes.txt",
        "doc.pdf",
    ] {
        assert!(!is_supported_archive_path(Path::new(bad)), "{bad}");
    }
}

#[test]
fn split_archives_are_grouped_including_spanned_zips() {
    let folder = TempDir::new().unwrap();
    let files = touch(
        folder.path(),
        &[
            "Album.part1.rar",
            "Album.part2.rar",
            "Old.rar",
            "Old.r00",
            "Pics.7z.001",
            "Pics.7z.002",
            "Single.zip",
            "Spanned.z01",
            "Spanned.zip",
        ],
    );
    let sets = sets_among(&files);
    assert_eq!(sets.len(), 5);
    assert_eq!(sets[4].format, Format::SevenZip);
    assert_eq!(sets[4].name(), "Spanned.zip");
    assert_eq!(sets[4].parts().count(), 2);
    assert_eq!(sets[4].completeness(), Completeness::Complete);
}

#[test]
fn shift_jis_zip_filenames_decode_cleanly_including_0x5c() {
    let folder = TempDir::new().unwrap();
    let (encoded, _, had_errors) = SHIFT_JIS.encode("音声/表現テスト.txt");
    assert!(!had_errors);
    let zip = folder.path().join("Jp.zip");
    make_raw_name_zip(&zip, &encoded, b"konnichiwa");

    let unpacked = run(&the_set(&[zip]), &[], folder.path()).unwrap();
    assert_eq!(unpacked.files.len(), 1);
    let expected_dir = folder.path().join("音声");
    let expected_file = expected_dir.join("表現テスト.txt");
    assert_eq!(unpacked.placed, expected_dir);
    assert_eq!(unpacked.files[0], expected_file);
    assert_eq!(fs::read(&expected_file).unwrap(), b"konnichiwa");
}

#[test]
fn skips_clutter_keeps_desktop_ini_and_nested_archives() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("Pack.zip");
    make_zip(
        &zip,
        &[
            ("Thumbs.db", b"junk"),
            (".DS_Store", b"junk"),
            ("__MACOSX/._a.txt", b"junk"),
            ("desktop.ini", b"[.ShellClassInfo]"),
            ("inner.zip", b"not-unpacked"),
            ("real.txt", b"hello"),
        ],
        None,
    );
    let unpacked = run(&the_set(std::slice::from_ref(&zip)), &[], folder.path()).unwrap();
    assert_eq!(unpacked.file_count, 3);
    assert_eq!(
        tree(folder.path()),
        [
            "Pack.zip",
            "Pack/desktop.ini",
            "Pack/inner.zip",
            "Pack/real.txt"
        ]
    );
}

#[test]
fn unsafe_paths_and_reserved_names_are_sanitized() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("Odd.zip");
    make_zip(
        &zip,
        &[
            ("../escape.txt", b"no"),
            ("CON.txt", b"dev"),
            ("bad?.txt", b"q"),
            ("end. ", b"dot"),
            ("ok.txt", b"yes"),
        ],
        None,
    );
    let unpacked = run(&the_set(&[zip]), &[], folder.path()).unwrap();
    assert_eq!(unpacked.left_out, vec!["../escape.txt"]);
    assert_eq!(
        tree(folder.path()),
        [
            "Odd.zip",
            "Odd/_CON.txt",
            "Odd/bad_.txt",
            "Odd/end",
            "Odd/ok.txt"
        ]
    );
}

#[test]
fn zip_passwords_and_progress_report_bytes_and_files() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("Locked.zip");
    make_zip(
        &zip,
        &[("a.bin", &[1_u8; 4_000]), ("b.bin", &[2_u8; 6_000])],
        Some("hunter2"),
    );
    let set = the_set(&[zip]);
    assert_eq!(
        problem_of(run(&set, &[], folder.path())),
        UnpackProblem::NeedsPassword
    );
    assert_eq!(
        problem_of(run(&set, &["wrong1", "wrong2"], folder.path())),
        UnpackProblem::WrongPassword { tried: 2 }
    );

    let mut events = Vec::new();
    let passwords = vec!["wrong".to_owned(), "hunter2".to_owned()];
    let work_folder = temp_work_folder_in(folder.path());
    let unpacked = unpack(
        &Request {
            set: &set,
            passwords: &passwords,
            place: UnpackPlace::Smart,
            target_folder: None,
            work_folder: &work_folder,
            disks: &ROOMY,
            cancel: &CancelToken::new(),
            pause: &PauseToken::new(),
            seven_zip_path: None,
            allow_parallel_zip: true,
            work_ledger: None,
        },
        &mut |p| events.push(p),
        &mut keep_both,
    )
    .unwrap();
    assert_eq!(unpacked.password, Some(2));
    assert_eq!(unpacked.used_password.as_deref(), Some("hunter2"));
    assert_eq!(
        events.last(),
        Some(&Progress {
            bytes_done: 10_000,
            bytes_total: 10_000,
            files_done: 2,
            files_total: 2,
        })
    );
}

#[test]
fn conflict_actions_replace_skip_keep_both_and_cancel() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("Album.zip");
    make_zip(&zip, &[("a.txt", b"new-a"), ("b.txt", b"new-b")], None);
    let set = the_set(std::slice::from_ref(&zip));

    // Pre-existing folder with an extra file that must NOT survive Replace (no merging).
    let existing = folder.path().join("Album");
    fs::create_dir(&existing).unwrap();
    fs::write(existing.join("stale.txt"), b"old").unwrap();

    // Cancel on conflict leaves destination untouched.
    let res = run_with(
        &set,
        &[],
        folder.path(),
        UnpackPlace::Smart,
        &ROOMY,
        &CancelToken::new(),
        &mut |_| None,
    );
    assert_eq!(res, Err(UnpackError::Cancelled));
    assert!(existing.join("stale.txt").exists());

    // Skip keeps existing folder intact and records skipped item (archive NOT deleted).
    let skipped = run_with(
        &set,
        &[],
        folder.path(),
        UnpackPlace::Smart,
        &ROOMY,
        &CancelToken::new(),
        &mut |_| {
            Some(ConflictResolution {
                action: ConflictAction::Skip,
                apply_to_all: false,
            })
        },
    )
    .unwrap();
    assert_eq!(skipped.skipped, vec!["Album"]);
    assert!(existing.join("stale.txt").exists());
    assert!(!recycle_archive_if_complete(&set, &skipped).unwrap());
    assert!(zip.exists());

    // Keep Both extracts to "Album (2)".
    let kept = run(&set, &[], folder.path()).unwrap();
    assert_eq!(kept.placed, folder.path().join("Album (2)"));
    assert!(existing.join("stale.txt").exists());

    // Replace recycles the entire old folder (no merging) and puts the new one at "Album".
    let replaced = run_with(
        &set,
        &[],
        folder.path(),
        UnpackPlace::Smart,
        &ROOMY,
        &CancelToken::new(),
        &mut |_| {
            Some(ConflictResolution {
                action: ConflictAction::Replace,
                apply_to_all: false,
            })
        },
    )
    .unwrap();
    assert_eq!(replaced.placed, existing);
    assert!(!existing.join("stale.txt").exists());
    assert_eq!(fs::read(existing.join("a.txt")).unwrap(), b"new-a");
}

#[test]
fn conflict_apply_to_all_only_asks_once() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("Loose.zip");
    make_zip(&zip, &[("one.txt", b"new1"), ("two.txt", b"new2")], None);
    fs::write(folder.path().join("one.txt"), b"old1").unwrap();
    fs::write(folder.path().join("two.txt"), b"old2").unwrap();

    let mut prompts = 0_usize;
    let unpacked = run_with(
        &the_set(&[zip]),
        &[],
        folder.path(),
        UnpackPlace::InPlace,
        &ROOMY,
        &CancelToken::new(),
        &mut |_| {
            prompts += 1;
            Some(ConflictResolution {
                action: ConflictAction::KeepBoth,
                apply_to_all: true,
            })
        },
    )
    .unwrap();
    assert_eq!(prompts, 1);
    assert_eq!(unpacked.files.len(), 2);
    assert!(folder.path().join("one (2).txt").exists());
    assert!(folder.path().join("two (2).txt").exists());
}

#[test]
fn rar_fixtures_unpack_passwords_and_missing_parts() {
    // RAR5 multi-part.
    let folder = TempDir::new().unwrap();
    let parts: Vec<PathBuf> = (1..=3)
        .map(|n| {
            fixture(
                &format!("rar5-vols.part{n}.rar"),
                folder.path(),
                &format!("Album.part{n}.rar"),
            )
        })
        .collect();
    let mut saw_progress = false;
    let passwords = Vec::new();
    let work = temp_work_folder_in(folder.path());
    let unpacked = unpack(
        &Request {
            set: &the_set(&parts[1..2]),
            passwords: &passwords,
            place: UnpackPlace::Smart,
            target_folder: None,
            work_folder: &work,
            disks: &ROOMY,
            cancel: &CancelToken::new(),
            pause: &PauseToken::new(),
            seven_zip_path: None,
            allow_parallel_zip: true,
            work_ledger: None,
        },
        &mut |p| {
            if p.files_total == 2 && p.bytes_total == 207_050 {
                saw_progress = true;
            }
        },
        &mut keep_both,
    )
    .unwrap();
    assert!(saw_progress);
    assert_eq!(unpacked.files.len(), 2);

    // RAR3 old volumes.
    let old_folder = TempDir::new().unwrap();
    let old_parts = [
        fixture("rar3-old.rar", old_folder.path(), "Old.rar"),
        fixture("rar3-old.r00", old_folder.path(), "Old.r00"),
        fixture("rar3-old.r01", old_folder.path(), "Old.r01"),
    ];
    let old_unpacked = run(&the_set(&old_parts[2..]), &[], old_folder.path()).unwrap();
    assert_eq!(old_unpacked.files.len(), 2);

    // Missing RAR volume.
    let missing_folder = TempDir::new().unwrap();
    let part = fixture("missing.part1.rar", missing_folder.path(), "Set.part1.rar");
    assert_eq!(
        problem_of(run(&the_set(&[part]), &[], missing_folder.path())),
        UnpackProblem::MissingPart {
            part: "Set.part2.rar".to_owned()
        }
    );

    // RAR passwords (shown and hidden headers).
    for fixture_name in ["rar5-psw.rar", "rar5-hpsw.rar", "rar3-comment-hpsw.rar"] {
        let pw_folder = TempDir::new().unwrap();
        let archive = fixture(fixture_name, pw_folder.path(), "Locked.rar");
        let set = the_set(&[archive]);
        assert_eq!(
            problem_of(run(&set, &[], pw_folder.path())),
            UnpackProblem::NeedsPassword,
            "{fixture_name}"
        );
        assert_eq!(
            problem_of(run(&set, &["nope"], pw_folder.path())),
            UnpackProblem::WrongPassword { tried: 1 },
            "{fixture_name}"
        );
        let ok = run(&set, &["nope", "password"], pw_folder.path()).unwrap();
        assert_eq!(ok.password, Some(2), "{fixture_name}");
        assert_eq!(ok.files.len(), 2, "{fixture_name}");
    }
}

#[test]
fn sevenz_plain_password_hidden_clutter_and_split() {
    let folder = TempDir::new().unwrap();
    let plain = folder.path().join("Plain.7z");
    make_7z_with_cli(
        &plain,
        &[
            ("a.txt", b"alpha"),
            ("b.txt", b"beta"),
            ("Thumbs.db", b"junk"),
            (".DS_Store", b"junk"),
            ("__MACOSX/._a.txt", b"junk"),
            ("desktop.ini", b"[ini]"),
        ],
        None,
        false,
        &["-t7z"],
    );

    let mut progress_events = Vec::new();
    let work = temp_work_folder_in(folder.path());
    let unpacked = unpack(
        &Request {
            set: &the_set(&[plain]),
            passwords: &[],
            place: UnpackPlace::Smart,
            target_folder: None,
            work_folder: &work,
            disks: &ROOMY,
            cancel: &CancelToken::new(),
            pause: &PauseToken::new(),
            seven_zip_path: None,
            allow_parallel_zip: true,
            work_ledger: None,
        },
        &mut |p| progress_events.push(p),
        &mut keep_both,
    )
    .unwrap();
    assert_eq!(unpacked.file_count, 3);
    assert_eq!(
        tree(folder.path()),
        [
            "Plain.7z",
            "Plain/a.txt",
            "Plain/b.txt",
            "Plain/desktop.ini"
        ]
    );
    assert_eq!(progress_events.last().unwrap().files_done, 3);
    assert_eq!(progress_events.last().unwrap().files_total, 3);

    // Password + hidden headers.
    let locked = folder.path().join("Hidden.7z");
    make_7z_with_cli(
        &locked,
        &[("secret.txt", b"top-secret")],
        Some("pw123"),
        true,
        &["-t7z"],
    );
    let set = the_set(&[locked]);
    assert_eq!(
        problem_of(run(&set, &[], folder.path())),
        UnpackProblem::NeedsPassword
    );
    assert_eq!(
        problem_of(run(&set, &["bad"], folder.path())),
        UnpackProblem::WrongPassword { tried: 1 }
    );
    let ok = run(&set, &["bad", "pw123"], folder.path()).unwrap();
    assert_eq!(ok.password, Some(2));
    assert_eq!(
        fs::read(folder.path().join("secret.txt")).unwrap(),
        b"top-secret"
    );

    // Split .7z.001.
    let data = noise(150_000);
    let big = folder.path().join("Big.7z");
    make_7z_with_cli(
        &big,
        &[("data.bin", &data)],
        None,
        false,
        &["-t7z", "-mx=0"],
    );
    let pieces = cut(&big, 60_000);
    let split_ok = run(&the_set(&pieces[..1]), &[], folder.path()).unwrap();
    assert_eq!(split_ok.placed, folder.path().join("data.bin"));
    assert_eq!(fs::read(folder.path().join("data.bin")).unwrap(), data);
}

#[test]
fn tar_and_compressed_tar_extract_inner_files() {
    let folder = TempDir::new().unwrap();
    let staging = TempDir::new().unwrap();
    fs::write(staging.path().join("one.txt"), b"one").unwrap();
    fs::write(staging.path().join("two.txt"), b"two").unwrap();

    let tar_path = folder.path().join("Bundle.tar");
    run_7z_create(
        &["a", "-ttar", "-y", &tar_path.to_string_lossy(), "*"],
        staging.path(),
    );
    let tar_gz_path = folder.path().join("Bundle.tar.gz");
    run_7z_create(
        &[
            "a",
            "-tgzip",
            "-y",
            &tar_gz_path.to_string_lossy(),
            &tar_path.to_string_lossy(),
        ],
        folder.path(),
    );
    fs::remove_file(&tar_path).unwrap();

    let unpacked = run(&the_set(&[tar_gz_path]), &[], folder.path()).unwrap();
    assert_eq!(unpacked.placed, folder.path().join("Bundle"));
    assert_eq!(tree(&folder.path().join("Bundle")), ["one.txt", "two.txt"]);
}

#[test]
fn no_room_damaged_and_cancel_leave_nothing_behind() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("Small.zip");
    make_zip(&zip, &[("a.bin", &[0_u8; 512])], None);
    let set = the_set(std::slice::from_ref(&zip));

    let no_room = problem_of(run_with(
        &set,
        &[],
        folder.path(),
        UnpackPlace::Smart,
        &Disk(Some(10_000_000)),
        &CancelToken::new(),
        &mut keep_both,
    ));
    assert!(matches!(no_room, UnpackProblem::NoRoom { .. }));

    let cancel = CancelToken::new();
    cancel.cancel();
    assert_eq!(
        run_with(
            &set,
            &[],
            folder.path(),
            UnpackPlace::Smart,
            &ROOMY,
            &cancel,
            &mut keep_both,
        ),
        Err(UnpackError::Cancelled)
    );
    assert_eq!(tree(folder.path()), ["Small.zip"]);

    let fake_rar = folder.path().join("Broken.rar");
    fs::write(&fake_rar, b"not a rar archive").unwrap();
    assert!(matches!(
        problem_of(run(&the_set(&[fake_rar]), &[], folder.path())),
        UnpackProblem::Damaged { .. }
    ));
}

fn make_large_blob(len: usize, seed: u8) -> Vec<u8> {
    let mut buf = vec![seed; len];
    // Stamp unique markers so corruption, truncation, or swapped entries cannot pass silently.
    for (pos, byte) in [seed, seed.wrapping_add(17), seed.wrapping_add(91), 0xA5]
        .into_iter()
        .enumerate()
    {
        if pos < len {
            buf[pos] = byte;
        }
        if len > pos {
            buf[len - 1 - pos] = byte ^ 0x5A;
        }
    }
    buf
}

#[test]
fn parallel_large_zip_extracts_plain_and_mixed_with_exact_progress() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("MixedLarge.zip");
    let big_size = (zips::DEFAULT_PARALLEL_ENTRY_MIN_BYTES as usize) + 200_000;
    let big_a = make_large_blob(big_size, 0x11);
    let big_b = make_large_blob(big_size, 0x22);
    let big_c = make_large_blob(big_size, 0x33);

    let mut small_names = Vec::new();
    let mut small_data = Vec::new();
    for i in 0..20_u8 {
        small_names.push(format!("small/item_{i:02}.bin"));
        small_data.push(vec![i; 1024]);
    }

    let mut writer = ZipWriter::new(File::create(&zip).unwrap());
    let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, data) in [
        ("big/one.bin", big_a.as_slice()),
        ("big/two.bin", big_b.as_slice()),
        ("three.bin", big_c.as_slice()),
    ] {
        writer.start_file(name, opts).unwrap();
        writer.write_all(data).unwrap();
    }
    for (name, data) in small_names.iter().zip(small_data.iter()) {
        writer.start_file(name, opts).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap();

    let set = the_set(std::slice::from_ref(&zip));
    let work_folder = temp_work_folder_in(folder.path());
    let mut last_progress = Progress::default();
    let unpacked = unpack(
        &Request {
            set: &set,
            passwords: &[],
            place: UnpackPlace::ArchiveFolder,
            target_folder: None,
            work_folder: &work_folder,
            disks: &ROOMY,
            cancel: &CancelToken::new(),
            pause: &PauseToken::new(),
            seven_zip_path: None,
            allow_parallel_zip: true,
            work_ledger: None,
        },
        &mut |p| last_progress = p,
        &mut keep_both,
    )
    .unwrap();

    let out = &unpacked.placed;
    assert_eq!(fs::read(out.join("big/one.bin")).unwrap(), big_a);
    assert_eq!(fs::read(out.join("big/two.bin")).unwrap(), big_b);
    assert_eq!(fs::read(out.join("three.bin")).unwrap(), big_c);
    for (name, data) in small_names.iter().zip(small_data.iter()) {
        assert_eq!(fs::read(out.join(name)).unwrap(), *data);
    }

    let expected_bytes = (big_size as u64) * 3 + 20 * 1024;
    let expected_files = 23_u64;
    assert_eq!(last_progress.bytes_total, expected_bytes);
    assert_eq!(last_progress.bytes_done, expected_bytes);
    assert_eq!(last_progress.files_total, expected_files);
    assert_eq!(last_progress.files_done, expected_files);
}

#[test]
fn parallel_large_zip_encrypted_aes256_and_wrong_password() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("SecretLarge.zip");
    let big_size = (zips::DEFAULT_PARALLEL_ENTRY_MIN_BYTES as usize) + 64_000;
    let big_a = make_large_blob(big_size, 0x44);
    let big_b = make_large_blob(big_size, 0x55);

    make_zip(
        &zip,
        &[("first.bin", &big_a), ("second.bin", &big_b)],
        Some("correct-horse"),
    );

    let set = the_set(std::slice::from_ref(&zip));
    let wrong = problem_of(run(&set, &["wrong-password"], folder.path()));
    assert!(matches!(wrong, UnpackProblem::WrongPassword { .. }));
    assert_eq!(tree(folder.path()), ["SecretLarge.zip"]);

    let unpacked = run(&set, &["correct-horse"], folder.path()).unwrap();
    assert_eq!(fs::read(unpacked.placed.join("first.bin")).unwrap(), big_a);
    assert_eq!(fs::read(unpacked.placed.join("second.bin")).unwrap(), big_b);
}

#[test]
fn parallel_large_zip_cancel_leaves_nothing_behind() {
    let folder = TempDir::new().unwrap();
    let zip = folder.path().join("CancelLarge.zip");
    let big_size = (zips::DEFAULT_PARALLEL_ENTRY_MIN_BYTES as usize) + 64_000;
    let big_a = make_large_blob(big_size, 0x66);
    let big_b = make_large_blob(big_size, 0x77);
    let big_c = make_large_blob(big_size, 0x88);

    make_zip(
        &zip,
        &[
            ("small.txt", b"trigger-cancel"),
            ("a.bin", &big_a),
            ("b.bin", &big_b),
            ("c.bin", &big_c),
        ],
        None,
    );

    let set = the_set(std::slice::from_ref(&zip));
    let cancel = CancelToken::new();
    let cancel_in_cb = cancel.clone();
    let work_folder = temp_work_folder_in(folder.path());
    let result = unpack(
        &Request {
            set: &set,
            passwords: &[],
            place: UnpackPlace::ArchiveFolder,
            target_folder: None,
            work_folder: &work_folder,
            disks: &ROOMY,
            cancel: &cancel,
            pause: &PauseToken::new(),
            seven_zip_path: None,
            allow_parallel_zip: true,
            work_ledger: None,
        },
        &mut |p| {
            if p.bytes_done > 0 {
                cancel_in_cb.cancel();
            }
        },
        &mut keep_both,
    );
    assert_eq!(result, Err(UnpackError::Cancelled));
    assert_eq!(tree(folder.path()), ["CancelLarge.zip"]);
}
