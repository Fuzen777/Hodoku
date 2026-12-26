//! Command-line argument parsing for GUI launches and single-instance handoffs.

use std::path::PathBuf;

use hodoku_core::context_menu::REMOVE_HANDLERS_ARG;
use hodoku_core::unpack::UnpackPlace;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchIntent {
    QuitForPublish {
        pid: u32,
    },
    RemoveHandlers,
    Manual,
    Stage {
        paths: Vec<PathBuf>,
    },
    AutoExtract {
        paths: Vec<PathBuf>,
        place: Option<UnpackPlace>,
        delete_after: Option<bool>,
        output: Option<PathBuf>,
    },
}

/// Buffers secondary single-instance launches that arrive before `AppState` finishes initializing.
#[derive(Debug, Default)]
pub struct StartupIntentBuffer {
    ready: bool,
    pending: Vec<LaunchIntent>,
}

impl StartupIntentBuffer {
    /// Buffers `intent` until `mark_ready_and_drain()` is called; afterwards returns `Some(intent)`
    /// for immediate dispatch.
    pub fn push_or_dispatch(&mut self, intent: LaunchIntent) -> Option<LaunchIntent> {
        if self.ready {
            Some(intent)
        } else {
            self.pending.push(intent);
            None
        }
    }

    /// Marks the app ready for direct dispatch and returns all buffered intents in arrival order.
    pub fn mark_ready_and_drain(&mut self) -> Vec<LaunchIntent> {
        self.ready = true;
        std::mem::take(&mut self.pending)
    }
}

/// Parses raw process arguments (excluding argv[0]).
pub fn parse_args<I, S>(args: I) -> LaunchIntent
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    if let Some(first) = items.first() {
        if let Some(pid_text) = first.strip_prefix("--quit-for-publish=")
            && let Ok(pid) = pid_text.parse::<u32>()
        {
            return LaunchIntent::QuitForPublish { pid };
        }
        if first == REMOVE_HANDLERS_ARG {
            return LaunchIntent::RemoveHandlers;
        }
    }

    let mut auto_extract = false;
    let mut place: Option<UnpackPlace> = None;
    let mut delete_after: Option<bool> = None;
    let mut output: Option<PathBuf> = None;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut iter = items.into_iter();
    let mut after_double_dash = false;

    while let Some(arg) = iter.next() {
        if after_double_dash {
            paths.push(PathBuf::from(arg));
            continue;
        }
        match arg.as_str() {
            "--" => after_double_dash = true,
            "--extract" => auto_extract = true,
            "--delete" => delete_after = Some(true),
            "--keep" => delete_after = Some(false),
            "--place" => {
                if let Some(val) = iter.next() {
                    place = parse_place(&val);
                }
            }
            "--output" | "-o" => {
                if let Some(val) = iter.next() {
                    output = Some(PathBuf::from(val));
                }
            }
            "--move-data" => {
                let _ = iter.next();
                let _ = iter.next();
            }
            _ => {
                if let Some(val) = arg.strip_prefix("--place=") {
                    place = parse_place(val);
                } else if let Some(val) = arg.strip_prefix("--output=") {
                    output = Some(PathBuf::from(val));
                } else if !arg.starts_with('-') {
                    paths.push(PathBuf::from(arg));
                }
            }
        }
    }

    if auto_extract && !paths.is_empty() {
        LaunchIntent::AutoExtract {
            paths,
            place,
            delete_after,
            output,
        }
    } else if !paths.is_empty() {
        LaunchIntent::Stage { paths }
    } else {
        LaunchIntent::Manual
    }
}

fn parse_place(raw: &str) -> Option<UnpackPlace> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "smart" => Some(UnpackPlace::Smart),
        "folder" | "archive-folder" | "archivefolder" => Some(UnpackPlace::ArchiveFolder),
        "here" | "in-place" | "inplace" => Some(UnpackPlace::InPlace),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manual_stage_extract_and_quit_intents() {
        assert_eq!(parse_args(Vec::<&str>::new()), LaunchIntent::Manual);
        assert_eq!(
            parse_args(["--quit-for-publish=4242"]),
            LaunchIntent::QuitForPublish { pid: 4242 }
        );
        assert_eq!(
            parse_args(["--remove-handlers"]),
            LaunchIntent::RemoveHandlers
        );
        assert_eq!(
            parse_args([r"D:\Archives\Album.zip"]),
            LaunchIntent::Stage {
                paths: vec![PathBuf::from(r"D:\Archives\Album.zip")]
            }
        );
        assert_eq!(
            parse_args([
                "--extract",
                "--place",
                "folder",
                "--delete",
                "--output",
                r"D:\Out",
                r"D:\Archives\A.zip",
            ]),
            LaunchIntent::AutoExtract {
                paths: vec![PathBuf::from(r"D:\Archives\A.zip")],
                place: Some(UnpackPlace::ArchiveFolder),
                delete_after: Some(true),
                output: Some(PathBuf::from(r"D:\Out")),
            }
        );
    }

    #[test]
    fn startup_buffer_queues_early_intents_until_ready() {
        let mut buffer = StartupIntentBuffer::default();
        let first = LaunchIntent::AutoExtract {
            paths: vec![PathBuf::from(r"D:\Archives\First.zip")],
            place: Some(UnpackPlace::Smart),
            delete_after: Some(false),
            output: None,
        };
        let second = LaunchIntent::AutoExtract {
            paths: vec![PathBuf::from(r"D:\Archives\Second.zip")],
            place: Some(UnpackPlace::Smart),
            delete_after: Some(false),
            output: None,
        };
        let third = LaunchIntent::Stage {
            paths: vec![PathBuf::from(r"D:\Archives\Third.zip")],
        };

        assert_eq!(buffer.push_or_dispatch(first.clone()), None);
        assert_eq!(buffer.push_or_dispatch(second.clone()), None);
        assert_eq!(buffer.mark_ready_and_drain(), vec![first, second]);
        assert!(buffer.mark_ready_and_drain().is_empty());
        assert_eq!(buffer.push_or_dispatch(third.clone()), Some(third));
    }

    #[test]
    fn skips_deelevate_and_move_data_flags() {
        assert_eq!(
            parse_args(["--no-deelevate", r"D:\Archives\Album.zip"]),
            LaunchIntent::Stage {
                paths: vec![PathBuf::from(r"D:\Archives\Album.zip")]
            }
        );
        assert_eq!(
            parse_args(["--move-data", "local", "12345"]),
            LaunchIntent::Manual
        );
        assert_eq!(
            parse_args(["--move-data", "appdata", "12345", r"D:\Archives\Album.zip"]),
            LaunchIntent::Stage {
                paths: vec![PathBuf::from(r"D:\Archives\Album.zip")]
            }
        );
    }
}
