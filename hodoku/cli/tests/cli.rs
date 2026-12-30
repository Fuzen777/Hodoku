//! Integration tests for the `hodoku` windowless command-line binary.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipWriter};

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_hodoku")
}

fn make_zip(path: &Path, entries: &[(&str, &[u8])], password: Option<&str>) {
    let mut writer = ZipWriter::new(File::create(path).unwrap());
    for (name, data) in entries {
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

#[test]
fn merge_preflights_before_writing_and_respects_script_policy() {
    for policy in ["merge", "merge-skip", "merge-replace", "merge-keep-both"] {
        let dir = TempDir::new().unwrap();
        let zip = dir.path().join("Game.zip");
        make_zip(
            &zip,
            &[
                ("Data/new", b"new"),
                ("Data/same", b"same"),
                ("Data/file.txt", b"new"),
                ("Data/file (2).txt", b"extra"),
            ],
            None,
        );
        let dest = dir.path().join("Game/Data");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("file.txt"), b"old").unwrap();
        fs::write(dest.join("same"), b"same").unwrap();
        fs::write(dest.join("other"), b"other").unwrap();
        let out = Command::new(bin())
            .args([
                "extract",
                "--no-saved-passwords",
                "--place",
                "folder",
                "--json",
                "--conflict",
                policy,
            ])
            .arg(&zip)
            .output()
            .unwrap();
        assert_eq!(
            out.status.success(),
            policy != "merge",
            "{policy}: {:?}",
            out
        );
        assert_eq!(
            fs::read(dest.join("file.txt")).unwrap(),
            if policy == "merge-replace" {
                b"new"
            } else {
                b"old"
            }
        );
        assert_eq!(fs::read(dest.join("other")).unwrap(), b"other");
        assert_eq!(dest.join("new").exists(), policy != "merge");
        assert!(!dest.join("same (2)").exists());
        if policy == "merge-keep-both" {
            assert_eq!(fs::read(dest.join("file (2).txt")).unwrap(), b"extra");
            assert_eq!(fs::read(dest.join("file (3).txt")).unwrap(), b"new");
        }
        assert!(zip.exists());
    }
}

#[test]
fn extracts_lists_and_reports_distinct_exit_codes() {
    let dir = TempDir::new().unwrap();
    let pw_file = dir.path().join("passwords.txt");

    // Plain zip with --place folder and --json output.
    let plain = dir.path().join("Sample.zip");
    make_zip(&plain, &[("hello.txt", b"world")], None);
    let out = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args([
            "extract",
            "--place",
            "folder",
            "--json",
            &plain.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        fs::read(dir.path().join("Sample").join("hello.txt")).unwrap(),
        b"world"
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\"event\":\"done\""));

    // Conflict skip leaves existing content intact.
    fs::write(dir.path().join("Sample").join("hello.txt"), b"original").unwrap();
    let skip_out = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args([
            "extract",
            "--place",
            "folder",
            "--conflict",
            "skip",
            &plain.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(skip_out.status.code(), Some(0));
    assert_eq!(
        fs::read(dir.path().join("Sample").join("hello.txt")).unwrap(),
        b"original"
    );

    // Unsupported extension -> exit code 8.
    let exe = dir.path().join("installer.exe");
    fs::write(&exe, b"MZ").unwrap();
    let bad = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args(["extract", &exe.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(8));

    // Damaged archive -> exit code 6.
    let broken = dir.path().join("Broken.zip");
    fs::write(&broken, b"not a zip").unwrap();
    let broken_out = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args(["extract", &broken.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(broken_out.status.code(), Some(6));

    // Password-protected zip: NeedsPassword (3), WrongPassword (4), then save & reuse (0).
    let locked = dir.path().join("Locked.zip");
    make_zip(&locked, &[("secret.txt", b"ok")], Some("sesame"));

    let needs_pw = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args(["extract", "--no-saved-passwords", &locked.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(needs_pw.status.code(), Some(3));

    let wrong_pw = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args([
            "extract",
            "--no-saved-passwords",
            "-p",
            "nope",
            &locked.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(wrong_pw.status.code(), Some(4));

    let ok_pw = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args([
            "extract",
            "-p",
            "sesame",
            "--save-password",
            "--conflict",
            "keep-both",
            &locked.to_string_lossy(),
        ])
        .output()
        .unwrap();
    assert_eq!(ok_pw.status.code(), Some(0));
    assert_eq!(fs::read(dir.path().join("secret.txt")).unwrap(), b"ok");

    // `passwords list` returns the saved password.
    let pw_list = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args(["passwords", "list"])
        .output()
        .unwrap();
    assert_eq!(pw_list.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&pw_list.stdout).trim(), "sesame");

    // `list` reads the archive using the saved password.
    let listed = Command::new(bin())
        .env("HODOKU_PASSWORDS_FILE", &pw_file)
        .args(["list", "--json", &locked.to_string_lossy()])
        .output()
        .unwrap();
    assert_eq!(listed.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&listed.stdout).contains("secret.txt"));
}
