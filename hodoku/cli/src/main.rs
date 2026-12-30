//! Windowless command-line interface for Hodoku's unpacking engine and shared passwords list.

use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use hodoku_core::cancel::CancelToken;
use hodoku_core::passwords::PasswordStore;
use hodoku_core::pause::PauseToken;
use hodoku_core::room::SystemDisks;
use hodoku_core::unpack::{
    ArchiveSet, Conflict, ConflictAction, ConflictResolution, Progress, Request, UnpackError,
    UnpackPlace, UnpackProblem, list_entries, recycle_archive_if_complete, sets_among,
    temp_work_folder_in, unpack,
};
use serde::Serialize;

#[derive(Debug, Parser)]
#[command(
    name = "hodoku",
    version,
    about = "Unpack archives using Hodoku's shared engine."
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Extract one or more archives (split archive parts are grouped automatically).
    Extract {
        /// Archive files to extract.
        #[arg(required = true)]
        archives: Vec<PathBuf>,
        /// Where extracted contents are placed.
        #[arg(long, value_enum, default_value_t = PlaceArg::Smart)]
        place: PlaceArg,
        /// Destination folder (defaults to each archive's own folder).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Move each archive and all of its parts to the Recycle Bin after complete extraction.
        #[arg(long)]
        delete: bool,
        /// How to handle destination name collisions.
        #[arg(long, value_enum)]
        conflict: Option<ConflictArg>,
        /// Candidate password (repeatable; tried before saved passwords).
        #[arg(short, long = "password")]
        passwords: Vec<String>,
        /// Ignore the shared saved archive passwords list.
        #[arg(long)]
        no_saved_passwords: bool,
        /// Save a working password to the shared list (or move it to the top).
        #[arg(long)]
        save_password: bool,
        /// Emit newline-delimited JSON progress and result events.
        #[arg(long)]
        json: bool,
        /// Suppress non-error progress output.
        #[arg(short, long)]
        quiet: bool,
    },
    /// Verify all entries without extracting files.
    Test {
        #[arg(required = true)]
        archives: Vec<PathBuf>,
        #[arg(short, long = "password")]
        passwords: Vec<String>,
        #[arg(long)]
        no_saved_passwords: bool,
    },
    /// List entries inside an archive without extracting it.
    List {
        archive: PathBuf,
        #[arg(short, long = "password")]
        passwords: Vec<String>,
        #[arg(long)]
        no_saved_passwords: bool,
        #[arg(long)]
        json: bool,
    },
    /// Manage the shared archive passwords list.
    Passwords {
        #[command(subcommand)]
        action: PasswordsAction,
    },
}

#[derive(Debug, Subcommand)]
enum PasswordsAction {
    /// Print all saved archive passwords (most recently used first).
    List,
    /// Add a password to the saved archive passwords list (or move it to the top).
    Add { password: String },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum PlaceArg {
    Smart,
    Folder,
    Here,
}

impl From<PlaceArg> for UnpackPlace {
    fn from(value: PlaceArg) -> Self {
        match value {
            PlaceArg::Smart => Self::Smart,
            PlaceArg::Folder => Self::ArchiveFolder,
            PlaceArg::Here => Self::InPlace,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ConflictArg {
    Merge,
    MergeReplace,
    MergeSkip,
    MergeKeepBoth,
    Ask,
    Replace,
    Skip,
    KeepBoth,
}

#[derive(Debug, Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
enum JsonEvent<'a> {
    Progress {
        archive: &'a str,
        #[serde(flatten)]
        progress: Progress,
    },
    Done {
        archive: String,
        placed: String,
        files: usize,
        bytes: u64,
        skipped: Vec<String>,
        deleted: bool,
        password_used: bool,
    },
    Error {
        archive: String,
        code: u8,
        kind: &'static str,
        message: String,
    },
}

fn emit_json(event: &JsonEvent<'_>) {
    if let Ok(line) = serde_json::to_string(event) {
        println!("{line}");
        let _ = io::stdout().flush();
    }
}

fn problem_exit_code(problem: &UnpackProblem) -> (u8, &'static str) {
    match problem {
        UnpackProblem::NeedsPassword => (3, "needsPassword"),
        UnpackProblem::WrongPassword { .. } => (4, "wrongPassword"),
        UnpackProblem::MissingPart { .. } => (5, "missingPart"),
        UnpackProblem::Damaged { .. } => (6, "damaged"),
        UnpackProblem::NoRoom { .. } => (7, "noRoom"),
        UnpackProblem::Unsupported { .. } => (8, "unsupported"),
        UnpackProblem::Write { .. } => (1, "write"),
    }
}

fn load_passwords(
    cli_passwords: &[String],
    no_saved: bool,
) -> (Vec<String>, Option<PasswordStore>) {
    let mut combined = Vec::new();
    for pw in cli_passwords {
        if !combined.contains(pw) {
            combined.push(pw.clone());
        }
    }
    if no_saved {
        return (combined, None);
    }
    let store = PasswordStore::open_default().ok();
    if let Some(store) = &store
        && let Ok(saved) = store.list()
    {
        for pw in saved {
            if !combined.contains(&pw) {
                combined.push(pw);
            }
        }
    }
    (combined, store)
}

fn prompt_conflict(conflict: &Conflict) -> Option<ConflictResolution> {
    let folders = conflict.incoming_is_dir && conflict.existing_is_dir;
    let batch = conflict.differing_files > 0;
    if batch {
        eprintln!(
            "{} files differ. First: {}",
            conflict.differing_files,
            conflict.existing_path.display()
        );
        eprint!("[R]eplace / Keep [E]xisting / [K]eep both / [C]ancel: ");
    } else {
        eprintln!(
            "Already exists: {}. Replace recycles the whole existing item.",
            conflict.existing_path.display()
        );
        if folders {
            eprint!("[M]erge / Merge a[L]l folders / ");
        }
        eprint!("[R]eplace / [K]eep both / Replace [A]ll / Keep [B]oth all / [C]ancel: ");
    }
    loop {
        let _ = io::stderr().flush();
        let mut line = String::new();
        if io::stdin().read_line(&mut line).ok()? == 0 {
            return None;
        }
        let (action, apply_to_all) = match line.trim().to_ascii_lowercase().as_str() {
            "m" | "merge" if folders => (ConflictAction::Merge, false),
            "l" | "merge-all" if folders => (ConflictAction::Merge, true),
            "e" | "keep-existing" if batch => (ConflictAction::Skip, false),
            "r" | "replace" => (ConflictAction::Replace, false),
            "k" | "keep" | "keep-both" | "keep both" => (ConflictAction::KeepBoth, false),
            "a" | "replace-all" | "replace all" if !batch => (ConflictAction::Replace, true),
            "b" | "keep-both-all" | "keep both all" if !batch => (ConflictAction::KeepBoth, true),
            "c" | "cancel" => return None,
            _ => {
                eprint!("Choose one of the listed actions: ");
                continue;
            }
        };
        return Some(ConflictResolution {
            action,
            apply_to_all,
        });
    }
}

struct ExtractOptions {
    archives: Vec<PathBuf>,
    place: PlaceArg,
    output: Option<PathBuf>,
    delete: bool,
    conflict_mode: Option<ConflictArg>,
    cli_passwords: Vec<String>,
    no_saved_passwords: bool,
    save_password: bool,
    json: bool,
    quiet: bool,
}

fn run_extract(opts: ExtractOptions, cancel: &CancelToken) -> ExitCode {
    let ExtractOptions {
        archives,
        place,
        output,
        delete,
        conflict_mode,
        cli_passwords,
        no_saved_passwords,
        save_password,
        json,
        quiet,
    } = opts;
    let resolved_conflict = conflict_mode.unwrap_or_else(|| {
        if io::stdin().is_terminal() && !json {
            ConflictArg::Ask
        } else {
            ConflictArg::KeepBoth
        }
    });

    // Reject unsupported file types upfront.
    for path in &archives {
        if !hodoku_core::unpack::is_supported_archive_path(path) {
            let msg = format!("unsupported archive file: {}", path.display());
            if json {
                emit_json(&JsonEvent::Error {
                    archive: path.display().to_string(),
                    code: 8,
                    kind: "unsupported",
                    message: msg,
                });
            } else {
                eprintln!("Error: {msg}");
            }
            return ExitCode::from(8);
        }
    }

    let sets: Vec<ArchiveSet> = sets_among(&archives);
    if sets.is_empty() {
        eprintln!("Error: no supported archives found.");
        return ExitCode::from(8);
    }

    let (passwords, password_store) = load_passwords(&cli_passwords, no_saved_passwords);
    let disks = SystemDisks;
    let drive_detector = hodoku_core::drive_kind::SystemDriveDetector::default();
    let pause = PauseToken::new();
    let mut worst_code: u8 = 0;

    for set in &sets {
        let name = set.name();
        let target_folder = output.as_deref().unwrap_or_else(|| set.folder());
        let work_folder = temp_work_folder_in(target_folder);
        let allow_parallel_zip =
            hodoku_core::drive_kind::DriveDetector::detect(&drive_detector, target_folder)
                .allow_parallel_zip();
        let request = Request {
            set,
            passwords: &passwords,
            place: place.into(),
            target_folder: output.as_deref(),
            work_folder: &work_folder,
            disks: &disks,
            cancel,
            pause: &pause,
            seven_zip_path: None,
            allow_parallel_zip,
            work_ledger: None,
        };

        let last_percent = std::cell::Cell::new(None);
        let mut on_progress = |progress: Progress| {
            if json {
                emit_json(&JsonEvent::Progress {
                    archive: &name,
                    progress,
                });
            } else if !quiet {
                let percent = progress
                    .bytes_done
                    .saturating_mul(100)
                    .checked_div(progress.bytes_total)
                    .or_else(|| {
                        progress
                            .files_done
                            .saturating_mul(100)
                            .checked_div(progress.files_total)
                    })
                    .unwrap_or(100);
                if last_percent.get() != Some(percent) {
                    last_percent.set(Some(percent));
                    eprint!(
                        "\r{name}: {percent}% ({}/{} files)",
                        progress.files_done, progress.files_total
                    );
                    let _ = io::stderr().flush();
                }
            }
        };

        let mut unresolved = None;
        let mut on_conflict = |conflict: &Conflict| -> Option<ConflictResolution> {
            match resolved_conflict {
                ConflictArg::Merge
                | ConflictArg::MergeReplace
                | ConflictArg::MergeSkip
                | ConflictArg::MergeKeepBoth => {
                    let action = if conflict.differing_files == 0
                        && conflict.existing_is_dir == conflict.incoming_is_dir
                    {
                        ConflictAction::Merge
                    } else {
                        match resolved_conflict {
                            ConflictArg::MergeReplace => ConflictAction::Replace,
                            ConflictArg::MergeSkip => ConflictAction::Skip,
                            ConflictArg::MergeKeepBoth => ConflictAction::KeepBoth,
                            _ if io::stdin().is_terminal() && !json => {
                                return prompt_conflict(conflict);
                            }
                            _ => {
                                unresolved = Some(format!(
                                    "Unresolved merge conflict at {}. Choose merge-replace, merge-skip or merge-keep-both.",
                                    conflict.existing_path.display()
                                ));
                                return None;
                            }
                        }
                    };
                    Some(ConflictResolution {
                        action,
                        apply_to_all: false,
                    })
                }
                ConflictArg::Replace => Some(ConflictResolution {
                    action: ConflictAction::Replace,
                    apply_to_all: true,
                }),
                ConflictArg::Skip => Some(ConflictResolution {
                    action: ConflictAction::Skip,
                    apply_to_all: true,
                }),
                ConflictArg::KeepBoth => Some(ConflictResolution {
                    action: ConflictAction::KeepBoth,
                    apply_to_all: true,
                }),
                ConflictArg::Ask => {
                    if !io::stdin().is_terminal() {
                        return Some(ConflictResolution {
                            action: ConflictAction::KeepBoth,
                            apply_to_all: true,
                        });
                    }
                    if !quiet && !json && last_percent.get().is_some() {
                        eprintln!();
                    }
                    prompt_conflict(conflict)
                }
            }
        };

        let result = unpack(&request, &mut on_progress, &mut on_conflict);
        if !quiet && !json && last_percent.get().is_some() {
            eprintln!();
        }

        match result {
            Ok(unpacked) => {
                if save_password
                    && let Some(used_pw) = &unpacked.used_password
                    && let Some(store) = &password_store
                {
                    let _ = store.record_used(used_pw);
                }

                let mut deleted = false;
                if delete {
                    match recycle_archive_if_complete(set, &unpacked) {
                        Ok(did_delete) => {
                            deleted = did_delete;
                            if !did_delete && !json && !quiet {
                                eprintln!(
                                    "Kept {name} because {} item(s) were skipped.",
                                    unpacked.skipped.len()
                                );
                            }
                        }
                        Err(err) => {
                            if json {
                                emit_json(&JsonEvent::Error {
                                    archive: name.clone(),
                                    code: 1,
                                    kind: "write",
                                    message: format!("couldn't recycle {name}: {err}"),
                                });
                            } else {
                                eprintln!("Error: couldn't recycle {name}: {err}");
                            }
                            if worst_code == 0 {
                                worst_code = 1;
                            }
                        }
                    }
                }

                if json {
                    emit_json(&JsonEvent::Done {
                        archive: name,
                        placed: unpacked.placed.display().to_string(),
                        files: unpacked.files.len(),
                        bytes: unpacked.bytes,
                        skipped: unpacked.skipped,
                        deleted,
                        password_used: unpacked.used_password.is_some(),
                    });
                } else if !quiet {
                    println!(
                        "Extracted {name} -> {} ({} file(s))",
                        unpacked.placed.display(),
                        unpacked.files.len()
                    );
                }
            }
            Err(UnpackError::Cancelled) if unresolved.is_some() => {
                let message = unresolved.unwrap_or_default();
                if json {
                    emit_json(&JsonEvent::Error {
                        archive: name,
                        code: 1,
                        kind: "conflict",
                        message,
                    });
                } else {
                    eprintln!("{message}");
                }
                worst_code = worst_code.max(1);
            }
            Err(UnpackError::Cancelled) => {
                if json {
                    emit_json(&JsonEvent::Error {
                        archive: name,
                        code: 130,
                        kind: "cancelled",
                        message: "cancelled".to_owned(),
                    });
                } else {
                    eprintln!("Cancelled.");
                }
                return ExitCode::from(130);
            }
            Err(UnpackError::Problem(problem)) => {
                let (code, kind) = problem_exit_code(&problem);
                let message = problem.to_string();
                if json {
                    emit_json(&JsonEvent::Error {
                        archive: name,
                        code,
                        kind,
                        message,
                    });
                } else {
                    eprintln!("Error ({name}): {message}");
                }
                worst_code = code;
            }
        }
    }

    ExitCode::from(worst_code)
}

fn run_list(
    archive: PathBuf,
    cli_passwords: Vec<String>,
    no_saved_passwords: bool,
    json: bool,
    cancel: &CancelToken,
) -> ExitCode {
    let Some(set) = ArchiveSet::from_path(&archive) else {
        let message = format!("unsupported archive file: {}", archive.display());
        if json {
            emit_json(&JsonEvent::Error {
                archive: archive.display().to_string(),
                code: 8,
                kind: "unsupported",
                message,
            });
        } else {
            eprintln!("Error: {message}");
        }
        return ExitCode::from(8);
    };
    let (passwords, _) = load_passwords(&cli_passwords, no_saved_passwords);
    match list_entries(&set, &passwords, None, cancel) {
        Ok(listing) => {
            if json {
                if let Ok(text) = serde_json::to_string(&listing) {
                    println!("{text}");
                }
            } else {
                for entry in &listing.entries {
                    let kind = if entry.is_dir {
                        "D"
                    } else if entry.is_symlink {
                        "L"
                    } else {
                        "F"
                    };
                    println!("{kind}\t{}\t{}", entry.size, entry.path);
                }
            }
            ExitCode::SUCCESS
        }
        Err(problem) => {
            let (code, kind) = problem_exit_code(&problem);
            let message = problem.to_string();
            if json {
                emit_json(&JsonEvent::Error {
                    archive: set.name(),
                    code,
                    kind,
                    message,
                });
            } else {
                eprintln!("Error ({}): {message}", set.name());
            }
            ExitCode::from(code)
        }
    }
}

fn run_passwords(action: PasswordsAction) -> ExitCode {
    let store = match PasswordStore::open_default() {
        Ok(store) => store,
        Err(err) => {
            eprintln!("Error: {err}");
            return ExitCode::from(1);
        }
    };
    match action {
        PasswordsAction::List => match store.list() {
            Ok(list) => {
                for pw in list {
                    println!("{pw}");
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("Error: {err}");
                ExitCode::from(1)
            }
        },
        PasswordsAction::Add { password } => match store.record_used(&password) {
            Ok(_) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("Error: {err}");
                ExitCode::from(1)
            }
        },
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let cancel = CancelToken::new();
    let handler_cancel = cancel.clone();
    let _ = ctrlc::set_handler(move || {
        handler_cancel.cancel();
    });

    match cli.command {
        Commands::Extract {
            archives,
            place,
            output,
            delete,
            conflict,
            passwords,
            no_saved_passwords,
            save_password,
            json,
            quiet,
        } => run_extract(
            ExtractOptions {
                archives,
                place,
                output,
                delete,
                conflict_mode: conflict,
                cli_passwords: passwords,
                no_saved_passwords,
                save_password,
                json,
                quiet,
            },
            &cancel,
        ),
        Commands::Test {
            archives,
            passwords,
            no_saved_passwords,
        } => {
            let (passwords, _) = load_passwords(&passwords, no_saved_passwords);
            let mut code = 0;
            for path in &archives {
                if !hodoku_core::unpack::is_supported_archive_path(path) {
                    eprintln!("Unsupported archive: {}", path.display());
                    code = 8;
                }
            }
            for set in sets_among(&archives) {
                match hodoku_core::unpack::test_archive(
                    &set,
                    &passwords,
                    None,
                    &cancel,
                    &PauseToken::new(),
                    &mut |_| {},
                ) {
                    Ok(_) => println!("Passed: {}", set.name()),
                    Err(UnpackError::Cancelled) => return ExitCode::from(130),
                    Err(UnpackError::Problem(problem)) => {
                        eprintln!("{}: {problem}", set.name());
                        code = code.max(problem_exit_code(&problem).0);
                    }
                }
            }
            ExitCode::from(code)
        }
        Commands::List {
            archive,
            passwords,
            no_saved_passwords,
            json,
        } => run_list(archive, passwords, no_saved_passwords, json, &cancel),
        Commands::Passwords { action } => run_passwords(action),
    }
}
