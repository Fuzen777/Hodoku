//! Hodoku's Tauri desktop shell: single-instance handoff, smart quick-job window delay,
//! queue/settings/passwords commands, and live theme/backdrop switching.

mod appearance;
mod args;
mod browse_icon;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use args::{LaunchIntent, StartupIntentBuffer};
use fuzen_launch::data_mover::{
    DataMoveOptions, DataMoveRequest, move_data_for_restart, restart_to_move,
};
use fuzen_launch::deelevate::{DeelevateOptions, DeelevateOutcome, try_deelevate_current_process};
use fuzen_launch::meta::{DataLocationKind, InstallStatus};
use fuzen_launch::{FileAssociationsStatus, WindowsRegistry as AssociationsRegistry};
use hodoku_core::browse::{
    self, BrowseArchiveInfo, DirectoryListing, FsPlace, InspectOutcome, ViewTempSession,
};
use hodoku_core::cancel::CancelToken;
use hodoku_core::channel::{APP_IDENTIFIER, IS_DEV_BUILD};
use hodoku_core::context_menu::{self, ContextMenuStatus, WindowsRegistry};
use hodoku_core::data_folder;
use hodoku_core::file_associations;
use hodoku_core::notifications::{JobEvent, NotificationTracker};
use hodoku_core::passwords::{PasswordStore, parse_box_lines};
use hodoku_core::queue::{
    EnqueueResult, ExtractionQueue, JobId, QueueEvent, QueueSnapshot, SelectionSpec, StageResult,
};
use hodoku_core::room::SystemDisks;
use hodoku_core::session_passwords::SessionPasswords;
use hodoku_core::settings::{
    AttentionMode, OpenAction, Settings, SettingsStore, UpdateMode as CoreUpdateMode,
};
use hodoku_core::taskbar::{self, TaskbarProgress};
use hodoku_core::unpack::{
    ArchiveEntry, ArchiveSet, ConflictResolution, UnpackPlace, UnpackProblem,
    is_supported_archive_path, sets_among,
};
use hodoku_core::window_delay::{
    LaunchMode, VisibilityAction, VisibilityInput, WindowVisibilityPolicy,
};
use hodoku_core::work_ledger::{LEDGER_FILENAME, WorkLedger};
use serde::Serialize;
use tauri::utils::config::AppDirectoriesOverride;
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{
    AppHandle, Emitter, Manager, RunEvent, State, UserAttentionType, WebviewWindow, WindowEvent,
};
use tauri_plugin_fuzen_notifications::{
    AppIdentity, FuzenNotificationsExt, NotificationInput, NotificationTone, OVERLAY_LABEL,
};
use tauri_plugin_fuzen_updater::{
    UpdateMode as PluginUpdateMode, handle_startup_args, restore_window_after_update,
};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_window_state::StateFlags;

const APP_NAME: &str = if IS_DEV_BUILD { "Hodoku Dev" } else { "Hodoku" };
const APP_ICON: &str = if IS_DEV_BUILD {
    include_str!("../../public/icon-dev.svg")
} else {
    include_str!("../../public/favicon.svg")
};
/// Dev never registers anything in Windows: the menu and the formats stay with the daily app.
const DEV_LEAVES_WINDOWS_ALONE: &str =
    "Hodoku Dev doesn't change the right-click menu or file types.";
const QUEUE_EVENT_NAME: &str = "hodoku://queue";
const NAV_EVENT_NAME: &str = "hodoku://nav";
const BROWSE_EVENT_NAME: &str = "hodoku://browse";
const MONITOR_INTERVAL: Duration = Duration::from_millis(100);
const UI_READY_FALLBACK: Duration = Duration::from_secs(3);
const TASKBAR_PROGRESS_INTERVAL: Duration = Duration::from_millis(250);

struct TaskbarState {
    wanted: TaskbarProgress,
    shown: TaskbarProgress,
    last_sent_at: Option<Instant>,
}

impl Default for TaskbarState {
    fn default() -> Self {
        Self {
            wanted: TaskbarProgress::Hidden,
            shown: TaskbarProgress::Hidden,
            last_sent_at: None,
        }
    }
}

#[derive(Default)]
struct TaskbarController {
    state: Mutex<TaskbarState>,
}

impl TaskbarController {
    fn update(&self, app: &AppHandle, snapshot: &QueueSnapshot) {
        let next = taskbar::compute(snapshot);
        let should_dispatch = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let kind_changed = !state.wanted.same_kind(next);
            let value_changed = state.wanted != next;
            if !value_changed {
                false
            } else if kind_changed
                || state
                    .last_sent_at
                    .is_none_or(|at| at.elapsed() >= TASKBAR_PROGRESS_INTERVAL)
            {
                state.wanted = next;
                state.last_sent_at = Some(Instant::now());
                true
            } else {
                state.wanted = next;
                false
            }
        };
        if should_dispatch {
            self.dispatch(app);
        }
    }

    fn sync_visible(&self, app: &AppHandle) {
        let needs_sync = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.wanted != state.shown
        };
        if needs_sync {
            self.dispatch(app);
        }
    }

    fn dispatch(&self, app: &AppHandle) {
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(controller) = handle.try_state::<Arc<TaskbarController>>() {
                controller.apply_on_main(&handle);
            }
        });
    }

    fn apply_on_main(&self, app: &AppHandle) {
        let wanted = {
            let state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.wanted == state.shown {
                return;
            }
            state.wanted
        };
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.set_progress_bar(progress_bar_state(wanted));
        }
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .shown = wanted;
    }
}

fn progress_bar_state(progress: TaskbarProgress) -> ProgressBarState {
    let (status, value) = match progress {
        TaskbarProgress::Hidden => (ProgressBarStatus::None, None),
        TaskbarProgress::Indeterminate => (ProgressBarStatus::Indeterminate, None),
        TaskbarProgress::Normal(pct) => (ProgressBarStatus::Normal, Some(pct.min(100))),
        TaskbarProgress::Paused(pct) => (ProgressBarStatus::Paused, Some(pct.min(100))),
        TaskbarProgress::Error(pct) => (ProgressBarStatus::Error, Some(pct.min(100))),
    };
    ProgressBarState {
        status: Some(status),
        progress: value,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AppInfo {
    version: String,
    is_dev: bool,
    portable: bool,
    install_status: InstallStatus,
    data_location: DataLocationKind,
    data_folder: String,
    other_data_folder: String,
    can_use_local_data: bool,
    passwords_file: String,
    backdrop_support: tauri_plugin_fuzen_backdrop::BackdropSupport,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PasswordsPayload {
    passwords: Vec<String>,
    path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct DroppedPathsInfo {
    archive_paths: Vec<String>,
    unsupported: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum BrowseArchiveResponse {
    Opened(BrowseArchiveInfo),
    #[serde(rename_all = "camelCase")]
    Locked {
        archive_path: String,
        name: String,
        format: String,
        folder: String,
        parts_count: usize,
        size_bytes: u64,
        tried: u32,
        wrong_attempt: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum OpenEntryResponse {
    Opened {
        path: String,
        unlocked: bool,
    },
    #[serde(rename_all = "camelCase")]
    NestedArchive {
        path: String,
        unlocked: bool,
    },
    #[serde(rename_all = "camelCase")]
    NeedsPassword {
        wrong_attempt: bool,
    },
}

struct BrowseSession {
    set: ArchiveSet,
    entries: Vec<ArchiveEntry>,
    has_encrypted: bool,
    verified_password: Option<String>,
    cached_inner_tar: Option<PathBuf>,
    missing_part: Option<String>,
}

struct AppState {
    data_folder: PathBuf,
    settings: Arc<SettingsStore>,
    passwords: PasswordStore,
    session_passwords: Arc<SessionPasswords>,
    queue: Arc<ExtractionQueue>,
    visibility: Mutex<VisibilityController>,
    browse_temp: ViewTempSession,
    browse_sessions: Mutex<HashMap<String, BrowseSession>>,
    pending_browse: Mutex<Option<String>>,
}

fn normalize_session_key(raw: &str) -> String {
    raw.strip_prefix(r"\\?\")
        .unwrap_or(raw)
        .replace('/', r"\")
        .to_lowercase()
}

fn primary_path_of(set: &ArchiveSet) -> PathBuf {
    set.first().map(Path::to_path_buf).unwrap_or_else(|| {
        set.parts()
            .next()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| set.folder().join(set.name()))
    })
}

struct VisibilityController {
    policy: WindowVisibilityPolicy,
    ui_ready: bool,
    show_requested_at: Option<Instant>,
    user_interacted: bool,
}

impl VisibilityController {
    fn new(mode: LaunchMode, show_after_secs: f64) -> Self {
        Self {
            policy: WindowVisibilityPolicy::new(mode, show_after_secs, Instant::now()),
            ui_ready: false,
            show_requested_at: None,
            user_interacted: false,
        }
    }
}

fn focus_window(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn flash_window(window: &WebviewWindow, critical: bool) {
    let kind = if critical {
        UserAttentionType::Critical
    } else {
        UserAttentionType::Informational
    };
    let _ = window.request_user_attention(Some(kind));
}

fn show_without_focus(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    flash_window(window, false);
}

fn bring_to_front_reliably(app: &AppHandle, window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    if app.fuzen_allows_notifications() {
        let _ = window.set_always_on_top(true);
        let _ = window.set_always_on_top(false);
        let _ = window.set_focus();
    } else {
        // Avoid interrupting fullscreen games or videos; flash the taskbar instead.
        flash_window(window, true);
    }
}

fn dispatch_job_events(app: &AppHandle, events: Vec<JobEvent>) {
    if events.is_empty() {
        return;
    }
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(state) = handle.try_state::<Arc<AppState>>() else {
            return;
        };
        let prefs = state.settings.get().notifications;
        let window = handle.get_webview_window("main");
        // Hodoku is closing, and an alert would bring back the window that keeps it running.
        if window.is_none() {
            return;
        }
        let is_visible = window
            .as_ref()
            .and_then(|w| w.is_visible().ok())
            .unwrap_or(false);
        let is_focused = window
            .as_ref()
            .and_then(|w| w.is_focused().ok())
            .unwrap_or(false);

        for event in events {
            match event {
                JobEvent::BatchPasswordRequired {
                    locked_count,
                    wrong_attempts,
                } => {
                    let message = if wrong_attempts == 0 {
                        if locked_count == 1 {
                            "1 queued archive needs a password before starting.".to_owned()
                        } else {
                            format!(
                                "{locked_count} queued archives need a password before starting."
                            )
                        }
                    } else {
                        format!(
                            "Password didn't unlock remaining archives ({wrong_attempts}). Try another."
                        )
                    };
                    match prefs.attention_mode {
                        AttentionMode::NotifyOnly => {
                            if let Some(win) = &window
                                && is_visible
                            {
                                flash_window(win, false);
                            }
                            if !is_focused || !is_visible {
                                handle.fuzen_notify(
                                    NotificationInput::info("Password Required", message)
                                        .with_tone(NotificationTone::Warning)
                                        .with_coalesce_key("password-required")
                                        .with_target("extract", "Extract"),
                                );
                            }
                        }
                        AttentionMode::ShowAndFlash => {
                            if let Some(win) = &window {
                                show_without_focus(win);
                            }
                        }
                        AttentionMode::BringToFront => {
                            if let Some(win) = &window {
                                bring_to_front_reliably(&handle, win);
                            }
                        }
                    }
                }
                JobEvent::PasswordRequired {
                    archive_name,
                    wrong_attempts,
                    ..
                } => {
                    let message = if wrong_attempts == 0 {
                        format!("Enter a password to continue extracting {archive_name}.")
                    } else {
                        format!(
                            "Password failed ({wrong_attempts}). Enter another for {archive_name}."
                        )
                    };
                    match prefs.attention_mode {
                        AttentionMode::NotifyOnly => {
                            if let Some(win) = &window
                                && is_visible
                            {
                                flash_window(win, false);
                            }
                            if !is_focused || !is_visible {
                                handle.fuzen_notify(
                                    NotificationInput::info("Password Required", message)
                                        .with_tone(NotificationTone::Warning)
                                        .with_coalesce_key("password-required")
                                        .with_target("extract", "Extract"),
                                );
                            }
                        }
                        AttentionMode::ShowAndFlash => {
                            if let Some(win) = &window {
                                show_without_focus(win);
                            }
                        }
                        AttentionMode::BringToFront => {
                            if let Some(win) = &window {
                                bring_to_front_reliably(&handle, win);
                            }
                        }
                    }
                }
                JobEvent::ConflictDetected {
                    archive_name,
                    conflict_name,
                    ..
                } => {
                    let message =
                        format!("{conflict_name} already exists while extracting {archive_name}.");
                    match prefs.attention_mode {
                        AttentionMode::NotifyOnly => {
                            if let Some(win) = &window
                                && is_visible
                            {
                                flash_window(win, false);
                            }
                            if !is_focused || !is_visible {
                                handle.fuzen_notify(
                                    NotificationInput::info("Name Conflict", message)
                                        .with_tone(NotificationTone::Warning)
                                        .with_coalesce_key("name-conflict")
                                        .with_target("extract", "Extract"),
                                );
                            }
                        }
                        AttentionMode::ShowAndFlash => {
                            if let Some(win) = &window {
                                show_without_focus(win);
                            }
                        }
                        AttentionMode::BringToFront => {
                            if let Some(win) = &window {
                                bring_to_front_reliably(&handle, win);
                            }
                        }
                    }
                }
                JobEvent::ExtractionFailed {
                    archive_name,
                    message,
                    ..
                } => {
                    if prefs.error_notifications && (!is_visible || !is_focused) {
                        handle.fuzen_notify(
                            NotificationInput::info(
                                "Extraction Failed",
                                format!("{archive_name}: {message}"),
                            )
                            .with_tone(NotificationTone::Error)
                            .with_coalesce_key("extraction-error")
                            .with_target("extract", "Extract"),
                        );
                    }
                }
            }
        }
    });
}

fn reveal_main_window(app: &AppHandle, state: &AppState) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let should_show = {
        let mut vis = state
            .visibility
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let requested = *vis.show_requested_at.get_or_insert_with(Instant::now);
        let ready = vis.ui_ready || requested.elapsed() >= UI_READY_FALLBACK;
        if ready && !vis.policy.is_shown() {
            vis.policy.mark_shown(Instant::now());
            true
        } else {
            false
        }
    };
    if should_show {
        focus_window(&window);
        if let Some(taskbar) = app.try_state::<Arc<TaskbarController>>() {
            taskbar.sync_visible(app);
        }
    }
}

fn start_visibility_monitor(app: AppHandle) {
    thread::spawn(move || {
        loop {
            thread::sleep(MONITOR_INTERVAL);
            let Some(state) = app.try_state::<Arc<AppState>>() else {
                return;
            };
            let agg = state.queue.aggregate_stats();
            let attention_mode = state.settings.get().notifications.attention_mode;
            let action = {
                let mut vis = state
                    .visibility
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let input = VisibilityInput {
                    now: Instant::now(),
                    bytes_done: agg.bytes_done,
                    bytes_total: agg.bytes_total,
                    files_done: agg.files_done,
                    files_total: agg.files_total,
                    needs_attention: agg.needs_attention
                        && attention_mode != AttentionMode::NotifyOnly,
                    all_finished: agg.all_finished,
                    all_succeeded_without_skips: agg.all_succeeded_without_skips,
                    user_interacted: vis.user_interacted,
                };
                let act = vis.policy.evaluate(&input);
                if act == VisibilityAction::Show {
                    vis.show_requested_at.get_or_insert_with(Instant::now);
                }
                act
            };

            match action {
                VisibilityAction::Show => {
                    reveal_main_window(&app, &state);
                }
                VisibilityAction::AutoClose => {
                    app.exit(0);
                    return;
                }
                VisibilityAction::StayHidden | VisibilityAction::StayVisible => {}
            }
        }
    });
}

fn handle_intent(app: &AppHandle, state: &Arc<AppState>, intent: LaunchIntent) {
    let settings = state.settings.get();
    match intent {
        LaunchIntent::QuitForPublish { pid } => {
            if pid == std::process::id() {
                app.exit(0);
            }
        }
        LaunchIntent::RemoveHandlers => {}
        LaunchIntent::Manual => {
            *state
                .pending_browse
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            {
                let mut vis = state
                    .visibility
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                vis.policy.pin_visible();
                vis.user_interacted = true;
            }
            reveal_main_window(app, state);
            if let Some(window) = app.get_webview_window("main") {
                focus_window(&window);
            }
            let _ = app.emit(NAV_EVENT_NAME, "extract");
        }
        LaunchIntent::Stage { paths } => match settings.open_action {
            OpenAction::Extract => {
                *state
                    .pending_browse
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                {
                    let mut vis = state
                        .visibility
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    vis.policy.note_enqueue(Instant::now());
                }
                state.queue.enqueue_paths(
                    &paths,
                    settings.default_place,
                    settings.default_delete,
                    None,
                );
                let _ = app.emit(NAV_EVENT_NAME, "extract");
            }
            OpenAction::Stage => {
                *state
                    .pending_browse
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                {
                    let mut vis = state
                        .visibility
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    vis.policy.pin_visible();
                    vis.user_interacted = true;
                }
                state.queue.stage_paths(&paths);
                reveal_main_window(app, state);
                if let Some(window) = app.get_webview_window("main") {
                    focus_window(&window);
                }
                let _ = app.emit(NAV_EVENT_NAME, "extract");
            }
            OpenAction::Browse => {
                {
                    let mut vis = state
                        .visibility
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    vis.policy.pin_visible();
                    vis.user_interacted = true;
                }
                let valid_paths: Vec<PathBuf> = paths
                    .iter()
                    .filter(|p| is_supported_archive_path(p))
                    .cloned()
                    .collect();
                let sets = sets_among(&valid_paths);
                let open_single_in_browser =
                    sets.len() == 1 && state.queue.snapshot().staged.is_empty();
                if open_single_in_browser {
                    let first_path_str = primary_path_of(&sets[0]).display().to_string();
                    *state
                        .pending_browse
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some(first_path_str.clone());
                    reveal_main_window(app, state);
                    if let Some(window) = app.get_webview_window("main") {
                        focus_window(&window);
                    }
                    let _ = app.emit(BROWSE_EVENT_NAME, first_path_str);
                } else {
                    *state
                        .pending_browse
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                    state.queue.stage_paths(&paths);
                    reveal_main_window(app, state);
                    if let Some(window) = app.get_webview_window("main") {
                        focus_window(&window);
                    }
                    let _ = app.emit(NAV_EVENT_NAME, "extract");
                }
            }
        },
        LaunchIntent::AutoExtract {
            paths,
            place,
            delete_after,
            output,
        } => {
            {
                let mut vis = state
                    .visibility
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                vis.policy.note_enqueue(Instant::now());
            }
            let place = place.unwrap_or(settings.default_place);
            let delete_after = delete_after.unwrap_or(settings.default_delete);
            state
                .queue
                .enqueue_paths(&paths, place, delete_after, output);
        }
    }
}

fn real_local_app_data_dir(app_identifier: &str) -> PathBuf {
    fuzen_launch::meta::local_app_data_dir()
        .map(|base| base.join(app_identifier))
        .unwrap_or_else(|_| PathBuf::from(app_identifier))
}

#[tauri::command]
fn app_info(app: AppHandle, state: State<'_, Arc<AppState>>) -> AppInfo {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| state.data_folder.clone());
    // Do not call `app.path().app_local_data_dir()` here because portable mode sets
    // `app_directories_override`, which redirects it back to `<exe_dir>\data`.
    let default_app_data = real_local_app_data_dir(&app.config().identifier);
    let resolved = data_folder::resolve_data_location(&exe_dir, &default_app_data, &[]);
    let is_local = data_folder::portable_folder().is_some()
        || resolved.data_location == DataLocationKind::Local;
    AppInfo {
        version: app.package_info().version.to_string(),
        is_dev: IS_DEV_BUILD,
        portable: resolved.install_status == InstallStatus::Portable || is_local,
        install_status: resolved.install_status,
        data_location: if is_local {
            DataLocationKind::Local
        } else {
            DataLocationKind::AppData
        },
        data_folder: state.data_folder.display().to_string(),
        other_data_folder: if is_local {
            default_app_data.display().to_string()
        } else {
            exe_dir
                .join(data_folder::PORTABLE_DATA_FOLDER)
                .display()
                .to_string()
        },
        can_use_local_data: resolved.can_use_local_data,
        passwords_file: state.passwords.path().display().to_string(),
        backdrop_support: tauri_plugin_fuzen_backdrop::BackdropSupport::detect(),
    }
}

#[tauri::command]
fn move_data_location(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    to_local: bool,
) -> Result<(), String> {
    if !IS_DEV_BUILD {
        state.queue.shut_down();
        state.session_passwords.clear_and_zeroize();
        state.browse_temp.cleanup();
        restart_to_move(to_local, &[]).map_err(|e| e.to_string())?;
        app.exit(0);
        return Ok(());
    }
    Err("Every copy of Hodoku Dev shares one data folder, so it can't be moved.".to_owned())
}

#[tauri::command]
fn ui_ready(app: AppHandle, state: State<'_, Arc<AppState>>) {
    let should_reveal = {
        let mut vis = state
            .visibility
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        vis.ui_ready = true;
        vis.show_requested_at.is_some() && !vis.policy.is_shown()
    };
    if should_reveal {
        reveal_main_window(&app, &state);
    }
}

#[tauri::command]
fn mark_interacted(state: State<'_, Arc<AppState>>) {
    let mut vis = state
        .visibility
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    vis.user_interacted = true;
    vis.policy.pin_visible();
}

#[tauri::command]
fn queue_snapshot(state: State<'_, Arc<AppState>>) -> QueueSnapshot {
    state.queue.snapshot()
}

#[tauri::command]
fn stage_archives(state: State<'_, Arc<AppState>>, paths: Vec<String>) -> StageResult {
    let mut vis = state
        .visibility
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    vis.user_interacted = true;
    vis.policy.pin_visible();
    drop(vis);
    let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    state.queue.stage_paths(&path_bufs)
}

#[tauri::command]
fn remove_staged(state: State<'_, Arc<AppState>>, archive_path: String) {
    state.queue.remove_staged(&archive_path);
}

#[tauri::command]
fn clear_staged(state: State<'_, Arc<AppState>>) {
    state.queue.clear_staged();
}

#[tauri::command]
fn extract_staged(
    state: State<'_, Arc<AppState>>,
    place: UnpackPlace,
    delete_after: bool,
    target_folder: Option<String>,
) -> Vec<JobId> {
    state.queue.extract_staged(
        place,
        delete_after,
        target_folder
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from),
    )
}

#[tauri::command]
fn test_archives(state: State<'_, Arc<AppState>>, paths: Vec<PathBuf>) -> Vec<u64> {
    state.queue.enqueue_tests(&paths)
}

#[tauri::command]
fn enqueue_archives(
    state: State<'_, Arc<AppState>>,
    paths: Vec<String>,
    place: UnpackPlace,
    delete_after: bool,
    target_folder: Option<String>,
) -> EnqueueResult {
    let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
    state.queue.enqueue_paths(
        &path_bufs,
        place,
        delete_after,
        target_folder
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from),
    )
}

#[tauri::command]
fn pause_job(state: State<'_, Arc<AppState>>, job_id: JobId) {
    state.queue.pause_job(job_id);
}

#[tauri::command]
fn resume_job(state: State<'_, Arc<AppState>>, job_id: JobId) {
    state.queue.resume_job(job_id);
}

#[tauri::command]
fn pause_all(state: State<'_, Arc<AppState>>) {
    state.queue.pause_all();
}

#[tauri::command]
fn resume_all(state: State<'_, Arc<AppState>>) {
    state.queue.resume_all();
}

#[tauri::command]
fn cancel_job(state: State<'_, Arc<AppState>>, job_id: JobId) {
    state.queue.cancel_job(job_id);
}

#[tauri::command]
fn retry_job(state: State<'_, Arc<AppState>>, job_id: JobId) {
    state.queue.retry_job(job_id);
}

#[tauri::command]
fn remove_job(state: State<'_, Arc<AppState>>, job_id: JobId) {
    state.queue.remove_job(job_id);
}

#[tauri::command]
fn clear_finished(state: State<'_, Arc<AppState>>) {
    state.queue.clear_finished();
}

#[tauri::command]
fn submit_password(
    state: State<'_, Arc<AppState>>,
    job_id: JobId,
    password: String,
    save_for_future: bool,
) {
    state
        .queue
        .submit_password(job_id, password, save_for_future);
}

#[tauri::command]
async fn submit_batch_password(
    state: State<'_, Arc<AppState>>,
    password: String,
    save_for_future: bool,
) -> Result<(), String> {
    let queue = Arc::clone(&state.queue);
    tauri::async_runtime::spawn_blocking(move || {
        queue.submit_batch_password(password, save_for_future);
    })
    .await
    .map_err(|err| err.to_string())
}

#[tauri::command]
fn skip_batch_passwords(state: State<'_, Arc<AppState>>) {
    state.queue.skip_batch_passwords();
}

#[tauri::command]
fn touch_password_prompt_activity(state: State<'_, Arc<AppState>>) {
    state.queue.touch_password_prompt_activity();
}

#[tauri::command]
fn resolve_conflict(
    state: State<'_, Arc<AppState>>,
    job_id: JobId,
    action: Option<hodoku_core::unpack::ConflictAction>,
    apply_to_all: bool,
) {
    let resolution = action.map(|action| ConflictResolution {
        action,
        apply_to_all,
    });
    state.queue.resolve_conflict(job_id, resolution);
}

#[tauri::command]
fn get_settings(state: State<'_, Arc<AppState>>) -> Settings {
    state.settings.get()
}

#[tauri::command]
fn context_menu_status() -> ContextMenuStatus {
    let Ok(exe) = std::env::current_exe() else {
        return ContextMenuStatus {
            registered: false,
            owned_by_this_copy: false,
            holder_path: None,
        };
    };
    context_menu::status(&WindowsRegistry, &exe)
}

#[tauri::command]
async fn file_associations_status(
    state: State<'_, Arc<AppState>>,
) -> Result<FileAssociationsStatus, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let portable = data_folder::portable_folder().is_some();
    Ok(file_associations::status(
        &AssociationsRegistry,
        &exe,
        &state.settings.get().file_associations,
        portable,
    ))
}

/// Applies the saved formats again, after another app or copy of Hodoku took them over.
#[tauri::command]
fn reapply_file_associations(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if IS_DEV_BUILD {
        return Err(DEV_LEAVES_WINDOWS_ALONE.to_owned());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let portable = data_folder::portable_folder().is_some();
    file_associations::apply(
        &AssociationsRegistry,
        &exe,
        &state.settings.get().file_associations,
        portable,
    )
    .map_err(|e| format!("couldn't update file associations: {e}"))
}

#[tauri::command]
fn open_default_apps_settings() -> Result<(), String> {
    fuzen_launch::open_default_apps_settings(file_associations::REGISTERED_APP_NAME)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_settings(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    settings: Settings,
) -> Result<Settings, String> {
    let previous = state.settings.get();
    let saved = state.settings.save(settings).map_err(|e| e.to_string())?;
    {
        let mut vis = state
            .visibility
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        vis.policy.set_show_after_secs(saved.show_window_after_secs);
    }
    state
        .queue
        .set_password_prompt_timeout_secs(saved.password_prompt_timeout_secs);
    state.queue.set_drive_concurrency(saved.drive_concurrency);
    if !IS_DEV_BUILD && saved.context_menu != previous.context_menu {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let portable = data_folder::portable_folder().is_some();
        context_menu::apply(&WindowsRegistry, &exe, &saved.context_menu, portable)
            .map_err(|e| format!("couldn't update right-click menu: {e}"))?;
    }
    if !IS_DEV_BUILD && saved.file_associations != previous.file_associations {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let portable = data_folder::portable_folder().is_some();
        file_associations::apply(
            &AssociationsRegistry,
            &exe,
            &saved.file_associations,
            portable,
        )
        .map_err(|e| format!("couldn't update file associations: {e}"))?;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = appearance::apply_theme(&window, saved.appearance.theme);
    }
    Ok(saved)
}

#[tauri::command]
fn get_passwords(state: State<'_, Arc<AppState>>) -> Result<PasswordsPayload, String> {
    let passwords = state.passwords.list().map_err(|e| e.to_string())?;
    Ok(PasswordsPayload {
        passwords,
        path: state.passwords.path().display().to_string(),
    })
}

#[tauri::command]
fn save_passwords(
    state: State<'_, Arc<AppState>>,
    base_snapshot: Vec<String>,
    text: String,
) -> Result<PasswordsPayload, String> {
    let edited = parse_box_lines(&text);
    let merged = state
        .passwords
        .replace_preserving_concurrent(&base_snapshot, &edited)
        .map_err(|e| e.to_string())?;
    Ok(PasswordsPayload {
        passwords: merged,
        path: state.passwords.path().display().to_string(),
    })
}

#[tauri::command]
fn take_pending_browse(state: State<'_, Arc<AppState>>) -> Option<String> {
    state
        .pending_browse
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

#[tauri::command]
fn inspect_dropped_paths(paths: Vec<String>) -> DroppedPathsInfo {
    let mut valid_paths = Vec::new();
    let mut unsupported = Vec::new();
    for raw in paths {
        let path = PathBuf::from(&raw);
        if is_supported_archive_path(&path) {
            valid_paths.push(path);
        } else {
            unsupported.push(raw);
        }
    }
    let archive_paths = sets_among(&valid_paths)
        .iter()
        .map(|set| primary_path_of(set).display().to_string())
        .collect();
    DroppedPathsInfo {
        archive_paths,
        unsupported,
    }
}

#[tauri::command]
async fn browse_archive(
    state: State<'_, Arc<AppState>>,
    path: String,
    password: Option<String>,
    save_for_future: Option<bool>,
) -> Result<BrowseArchiveResponse, String> {
    let app_state = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        {
            let mut vis = app_state
                .visibility
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            vis.user_interacted = true;
            vis.policy.pin_visible();
        }
        let target_path = PathBuf::from(&path);
        let raw_key = normalize_session_key(&path);
        let maybe_set = ArchiveSet::from_path(&target_path);
        let maybe_key = maybe_set
            .as_ref()
            .map(|set| normalize_session_key(&primary_path_of(set).display().to_string()));
        // Acknowledge matching pending_browse as soon as the frontend actually starts opening it,
        // so StrictMode remounts don't lose it before invocation and errors don't loop forever.
        {
            let mut pending = app_state
                .pending_browse
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if pending.as_deref().is_some_and(|p| {
                let norm = normalize_session_key(p);
                norm == raw_key || maybe_key.as_deref() == Some(norm.as_str())
            }) {
                *pending = None;
            }
        }
        let set = maybe_set.ok_or_else(|| "This file isn't a supported archive.".to_owned())?;
        let key = maybe_key.unwrap_or_else(|| raw_key.clone());

        let explicit_password = password.filter(|pw| !pw.is_empty());
        let mut candidates = Vec::new();
        if let Some(pw) = &explicit_password {
            candidates.push(pw.clone());
        } else {
            let cached_pw = app_state
                .browse_sessions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&key)
                .and_then(|session| session.verified_password.clone());
            if let Some(pw) = cached_pw {
                candidates.push(pw);
            }
            if let Ok(saved) = app_state.passwords.list() {
                for pw in app_state.session_passwords.combined_with(saved) {
                    if !candidates.contains(&pw) {
                        candidates.push(pw);
                    }
                }
            } else {
                for pw in app_state.session_passwords.list() {
                    if !candidates.contains(&pw) {
                        candidates.push(pw);
                    }
                }
            }
        }

        let tar_cache_dir = app_state.browse_temp.tar_cache_dir();
        let cancel = CancelToken::new();
        let outcome = browse::inspect_archive(&set, &candidates, &tar_cache_dir, None, &cancel)
            .map_err(|problem| problem.to_string())?;

        match outcome {
            InspectOutcome::Opened {
                info,
                used_password,
                cached_inner_tar,
            } => {
                if let Some(used_pw) = &used_password {
                    if explicit_password.is_some() {
                        app_state.session_passwords.add(used_pw);
                    }
                    let should_save = if explicit_password.is_some() {
                        save_for_future.unwrap_or(true)
                    } else {
                        app_state
                            .passwords
                            .list()
                            .is_ok_and(|saved| saved.contains(used_pw))
                    };
                    if should_save {
                        let _ = app_state.passwords.record_used(used_pw);
                    }
                }
                let session = BrowseSession {
                    set,
                    entries: info.entries.clone(),
                    has_encrypted: info.has_encrypted,
                    verified_password: used_password,
                    cached_inner_tar,
                    missing_part: info.missing_part.clone(),
                };
                app_state
                    .browse_sessions
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(key, session);
                Ok(BrowseArchiveResponse::Opened(info))
            }
            InspectOutcome::Locked {
                archive_path,
                name,
                format,
                folder,
                parts_count,
                size_bytes,
                tried,
            } => Ok(BrowseArchiveResponse::Locked {
                archive_path,
                name,
                format,
                folder,
                parts_count,
                size_bytes,
                tried,
                wrong_attempt: explicit_password.is_some(),
            }),
        }
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
async fn preview_entry(
    state: State<'_, Arc<AppState>>,
    archive_path: String,
    entry_index: u32,
    password: Option<String>,
    text: bool,
) -> Result<tauri::ipc::Response, String> {
    let state = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        static PREVIEW: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = PREVIEW
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = normalize_session_key(&archive_path);
        let (set, entry, tar, verified) = {
            let sessions = state
                .browse_sessions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let session = sessions.get(&key).ok_or("Archive closed")?;
            let entry = session
                .entries
                .iter()
                .find(|entry| entry.index == entry_index)
                .ok_or("Missing entry")?;
            (
                session.set.clone(),
                entry.clone(),
                session.cached_inner_tar.clone(),
                session.verified_password.clone(),
            )
        };
        let candidates = if let Some(password) = password {
            vec![password]
        } else {
            let mut candidates = state
                .session_passwords
                .combined_with(state.passwords.list().unwrap_or_default());
            if let Some(password) = verified {
                candidates.insert(0, password);
            }
            candidates
        };
        match browse::preview_entry(&set, &entry, tar.as_deref(), &candidates, text) {
            Ok((data, used)) => {
                if let Some(password) = used {
                    state.session_passwords.add(&password);
                }
                Ok(tauri::ipc::Response::new(data))
            }
            Err(UnpackProblem::NeedsPassword | UnpackProblem::WrongPassword { .. }) => {
                Err("locked".to_owned())
            }
            Err(problem) => Err(problem.to_string()),
        }
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
async fn open_archive_entry(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    archive_path: String,
    entry_index: u32,
    password: Option<String>,
    save_for_future: Option<bool>,
) -> Result<OpenEntryResponse, String> {
    let app_state = Arc::clone(state.inner());
    let app_handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let key = normalize_session_key(&archive_path);
        let (set, entry, has_encrypted, cached_inner_tar, session_pw) = {
            let sessions = app_state
                .browse_sessions
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let session = sessions
                .get(&key)
                .ok_or_else(|| "This archive isn't open right now.".to_owned())?;
            let entry = session
                .entries
                .iter()
                .find(|e| e.index == entry_index)
                .cloned()
                .ok_or_else(|| "The selected file wasn't found in this archive.".to_owned())?;
            (
                session.set.clone(),
                entry,
                session.has_encrypted,
                session.cached_inner_tar.clone(),
                session.verified_password.clone(),
            )
        };

        let explicit_password = password.filter(|pw| !pw.is_empty());
        let mut candidates = Vec::new();
        if let Some(pw) = &explicit_password {
            candidates.push(pw.clone());
        } else {
            if let Some(pw) = session_pw {
                candidates.push(pw);
            }
            if let Ok(saved) = app_state.passwords.list() {
                for pw in app_state.session_passwords.combined_with(saved) {
                    if !candidates.contains(&pw) {
                        candidates.push(pw);
                    }
                }
            } else {
                for pw in app_state.session_passwords.list() {
                    if !candidates.contains(&pw) {
                        candidates.push(pw);
                    }
                }
            }
        }

        let files_dir = app_state.browse_temp.files_dir();
        let cancel = CancelToken::new();
        let result = browse::extract_entry_for_open(
            &set,
            &entry,
            &candidates,
            &files_dir,
            cached_inner_tar.as_deref(),
            &SystemDisks,
            None,
            &cancel,
        );

        match result {
            Ok(opened) => {
                let mut unlocked = !has_encrypted;
                if let Some(used_pw) = &opened.used_password {
                    unlocked = true;
                    if explicit_password.is_some() {
                        app_state.session_passwords.add(used_pw);
                    }
                    let should_save = if explicit_password.is_some() {
                        save_for_future.unwrap_or(true)
                    } else {
                        app_state
                            .passwords
                            .list()
                            .is_ok_and(|saved| saved.contains(used_pw))
                    };
                    if should_save {
                        let _ = app_state.passwords.record_used(used_pw);
                    }
                    let mut sessions = app_state
                        .browse_sessions
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if let Some(session) = sessions.get_mut(&key) {
                        session.verified_password = Some(used_pw.clone());
                    }
                }
                let opened_path = opened.path.display().to_string();
                if is_supported_archive_path(&opened.path) {
                    return Ok(OpenEntryResponse::NestedArchive {
                        path: opened_path,
                        unlocked,
                    });
                }
                app_handle
                    .opener()
                    .open_path(&opened_path, None::<&str>)
                    .map_err(|e| e.to_string())?;
                Ok(OpenEntryResponse::Opened {
                    path: opened_path,
                    unlocked,
                })
            }
            Err(UnpackProblem::NeedsPassword | UnpackProblem::WrongPassword { .. }) => {
                Ok(OpenEntryResponse::NeedsPassword {
                    wrong_attempt: explicit_password.is_some(),
                })
            }
            Err(problem) => Err(problem.to_string()),
        }
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
fn extract_archive_entries(
    state: State<'_, Arc<AppState>>,
    archive_path: String,
    selected_paths: Vec<String>,
    strip_prefix: Option<String>,
    target_folder: String,
) -> Result<JobId, String> {
    let key = normalize_session_key(&archive_path);
    let (set, expanded, verified_password, cached_inner_tar, allow_partial) = {
        let sessions = state
            .browse_sessions
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let session = sessions
            .get(&key)
            .ok_or_else(|| "This archive isn't open right now.".to_owned())?;
        let expanded = browse::expand_selection(&session.entries, &selected_paths);
        if expanded.entry_indices.is_empty() {
            return Err("No extractable files or folders are selected.".to_owned());
        }
        (
            session.set.clone(),
            expanded,
            session.verified_password.clone(),
            session.cached_inner_tar.clone(),
            session.missing_part.is_some(),
        )
    };
    let strip = strip_prefix.filter(|s| !s.trim().is_empty());
    let dest = PathBuf::from(target_folder);
    let job_id = state.queue.enqueue_selected(
        set,
        SelectionSpec {
            entry_indices: expanded.entry_indices,
            entry_paths: expanded.entry_paths,
            strip_prefix: strip,
            expected_bytes: expanded.total_bytes,
            expected_files: expanded.file_count,
            cached_inner_tar,
            allow_partial,
        },
        selected_paths.len(),
        dest,
        verified_password,
    );
    Ok(job_id)
}

#[tauri::command]
async fn list_browse_places() -> Result<Vec<FsPlace>, String> {
    tauri::async_runtime::spawn_blocking(browse::list_places)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn list_browse_directory(path: String) -> Result<DirectoryListing, String> {
    tauri::async_runtime::spawn_blocking(move || browse::list_directory_filtered(Path::new(&path)))
        .await
        .map_err(|err| err.to_string())?
}

#[tauri::command]
fn reveal_in_explorer(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .reveal_item_in_dir(&path)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_path(app: AppHandle, path: String) -> Result<(), String> {
    app.opener()
        .open_path(path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_data_folder(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    fs::create_dir_all(&state.data_folder).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(state.data_folder.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_passwords_folder(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    if let Some(parent) = state.passwords.path().parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        app.opener()
            .open_path(parent.display().to_string(), None::<&str>)
            .map_err(|e| e.to_string())
    } else {
        Err("couldn't locate passwords folder".to_owned())
    }
}

fn map_update_mode(mode: CoreUpdateMode) -> PluginUpdateMode {
    match mode {
        CoreUpdateMode::Manual => PluginUpdateMode::Manual,
        CoreUpdateMode::Notify => PluginUpdateMode::Notify,
        CoreUpdateMode::Download => PluginUpdateMode::Download,
        CoreUpdateMode::Auto => PluginUpdateMode::Auto,
    }
}

fn configure_portable_if_marked(context: &mut tauri::Context) {
    if IS_DEV_BUILD {
        return;
    }
    let Some(exe) = std::env::current_exe().ok() else {
        return;
    };
    if let Some(dir) = exe.parent() {
        let _ = data_folder::migrate_legacy_portable_markers(dir);
    }
    let Some(folder) = data_folder::portable_folder_of(&exe) else {
        return;
    };
    context.config_mut().app.app_directories_override = Some(AppDirectoriesOverride::Root(
        folder.join(data_folder::PORTABLE_DATA_FOLDER),
    ));
    data_folder::set_portable_folder(folder);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let initial_intent = args::parse_args(raw_args.iter().map(String::as_str));
    if matches!(initial_intent, LaunchIntent::RemoveHandlers) {
        if !IS_DEV_BUILD && let Ok(exe) = std::env::current_exe() {
            let _ = context_menu::unregister(&WindowsRegistry, &exe);
            let _ = file_associations::unregister(&AssociationsRegistry, &exe);
        }
        return;
    }

    let deelevate_options = DeelevateOptions::new()
        .with_opt_out_flag("--quit-for-publish=")
        .with_opt_out_flag("--remove-handlers");
    if matches!(
        try_deelevate_current_process(&deelevate_options),
        DeelevateOutcome::Relaunched
    ) {
        return;
    }

    if !IS_DEV_BUILD
        && let Some(move_request) = DataMoveRequest::parse_args(&raw_args)
        && let Ok(exe) = std::env::current_exe()
        && let Some(app_root) = exe.parent()
    {
        let app_data_dir = real_local_app_data_dir(APP_IDENTIFIER);
        let _ = move_data_for_restart(
            app_root,
            &app_data_dir,
            move_request,
            &DataMoveOptions::default(),
        );
    }

    let startup_args = handle_startup_args();

    let mut context = tauri::generate_context!();
    tauri_plugin_fuzen_dev::apply_channel(&mut context, IS_DEV_BUILD);
    configure_portable_if_marked(&mut context);

    let startup_intents = Arc::new(Mutex::new(StartupIntentBuffer::default()));
    let startup_intents_cb = Arc::clone(&startup_intents);
    let startup_intents_setup = Arc::clone(&startup_intents);

    let shared_state_for_updater: Arc<Mutex<Option<Arc<AppState>>>> = Arc::new(Mutex::new(None));
    let busy_state_ref = Arc::clone(&shared_state_for_updater);
    let exit_state_ref = Arc::clone(&shared_state_for_updater);
    let restored_after_update = startup_args.restore_mode;

    let initial_mode = if matches!(initial_intent, LaunchIntent::QuitForPublish { .. }) {
        PluginUpdateMode::Manual
    } else {
        data_folder::resolve(cfg!(debug_assertions), None)
            .and_then(|dir| SettingsStore::open(dir.join("settings.json")).ok())
            .map(|store| map_update_mode(store.get().update_mode))
            .unwrap_or(PluginUpdateMode::Notify)
    };

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(
            move |app, raw_args, _cwd| {
                let intent = args::parse_args(raw_args.into_iter().skip(1));
                let immediate = startup_intents_cb
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push_or_dispatch(intent);
                if let Some(intent) = immediate
                    && let Some(state) = app.try_state::<Arc<AppState>>()
                {
                    handle_intent(app, &state, intent);
                }
            },
        ))
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .with_denylist(&[OVERLAY_LABEL])
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_fuzen_title_bar::init())
        .plugin(tauri_plugin_fuzen_backdrop::init())
        .plugin(
            tauri_plugin_fuzen_notifications::Builder::new()
                .app_identity(AppIdentity {
                    id: if IS_DEV_BUILD { "hodoku-dev" } else { "hodoku" }.to_owned(),
                    name: APP_NAME.to_owned(),
                    short_name: Some("HD".to_owned()),
                    icon_svg: Some(APP_ICON.to_owned()),
                })
                .build(),
        )
        // The alert window stays hidden between two alerts, and would keep Hodoku running without a window.
        .on_window_event(|window, event| {
            if window.label() == "main" && matches!(event, WindowEvent::Destroyed) {
                window.app_handle().fuzen_clear_notifications();
            }
        });

    if IS_DEV_BUILD {
        builder = builder.plugin(tauri_plugin_fuzen_dev::init());
    }

    let updater_builder = tauri_plugin_fuzen_updater::Builder::new()
        .dev_build(IS_DEV_BUILD)
        .companion_paths(["cli", "resources"])
        .initial_mode(initial_mode)
        .is_busy(move || {
            let guard = busy_state_ref
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.as_ref().is_some_and(|st| {
                st.queue
                    .snapshot()
                    .jobs
                    .iter()
                    .any(|job| !job.status.is_terminal())
            })
        })
        .on_before_exit(move || {
            let guard = exit_state_ref
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(st) = guard.as_ref() {
                st.queue.shut_down();
                st.session_passwords.clear_and_zeroize();
                st.browse_temp.cleanup();
            }
        });

    updater_builder
        .register(builder)
        .setup(move |app| {
            // A publish request can race with the original process exiting.
            if matches!(initial_intent, LaunchIntent::QuitForPublish { .. }) {
                app.handle().exit(0);
                return Ok(());
            }
            let window = app
                .get_webview_window("main")
                .expect("tauri.conf.json defines main window");
            let data_dir =
                data_folder::resolve(cfg!(debug_assertions), app.path().app_local_data_dir().ok())
                    .ok_or("couldn't determine Hodoku data folder")?;
            fs::create_dir_all(&data_dir)?;

            let settings = Arc::new(SettingsStore::open(data_dir.join("settings.json"))?);
            let passwords = PasswordStore::open_default()?;
            let session_passwords = Arc::new(SessionPasswords::new());
            let current_settings = settings.get();

            let _ = appearance::apply_theme(&window, current_settings.appearance.theme);

            let taskbar = Arc::new(TaskbarController::default());
            app.manage(Arc::clone(&taskbar));

            let tracker = Arc::new(Mutex::new(NotificationTracker::default()));
            let emitter_handle = app.handle().clone();
            let taskbar_handle = Arc::clone(&taskbar);
            let tracker_handle = Arc::clone(&tracker);
            let queue = ExtractionQueue::open_default_with_session(
                Arc::clone(&session_passwords),
                Arc::new(move |event| {
                    let QueueEvent::Snapshot(snap) = event;
                    taskbar_handle.update(&emitter_handle, &snap);
                    let job_events = tracker_handle
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .observe(&snap);
                    dispatch_job_events(&emitter_handle, job_events);
                    let _ = emitter_handle.emit(QUEUE_EVENT_NAME, snap);
                }),
            )?;
            queue.set_password_prompt_timeout_secs(current_settings.password_prompt_timeout_secs);
            queue.set_drive_concurrency(current_settings.drive_concurrency);

            let launch_mode = match &initial_intent {
                LaunchIntent::Manual | LaunchIntent::RemoveHandlers => LaunchMode::Manual,
                LaunchIntent::Stage { .. } => {
                    if current_settings.open_action == OpenAction::Extract {
                        LaunchMode::AutoExtract
                    } else {
                        LaunchMode::Staged
                    }
                }
                LaunchIntent::AutoExtract { .. } => LaunchMode::AutoExtract,
                LaunchIntent::QuitForPublish { .. } => LaunchMode::Manual,
            };

            if !IS_DEV_BUILD && let Ok(exe) = std::env::current_exe() {
                let portable = data_folder::portable_folder().is_some();
                if current_settings.context_menu.is_enabled(portable) {
                    let _ = context_menu::apply(
                        &WindowsRegistry,
                        &exe,
                        &current_settings.context_menu,
                        portable,
                    );
                }
                let _ = file_associations::refresh(
                    &AssociationsRegistry,
                    &exe,
                    &current_settings.file_associations,
                    portable,
                );
            }

            let work_ledger = Arc::new(WorkLedger::open(data_dir.join(LEDGER_FILENAME)));
            let sweep_ledger = Arc::clone(&work_ledger);
            thread::spawn(move || {
                let _ = sweep_ledger.sweep_stale();
            });
            queue.set_work_ledger(Arc::clone(&work_ledger));

            let state = Arc::new(AppState {
                data_folder: data_dir,
                settings,
                passwords,
                session_passwords,
                queue,
                visibility: Mutex::new(VisibilityController::new(
                    launch_mode,
                    current_settings.show_window_after_secs,
                )),
                browse_temp: ViewTempSession::new_with_ledger(work_ledger),
                browse_sessions: Mutex::new(HashMap::new()),
                pending_browse: Mutex::new(None),
            });
            app.manage(Arc::clone(&state));
            *shared_state_for_updater
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Arc::clone(&state));

            let silent_update_restore = restored_after_update.defers_whats_new()
                && restore_window_after_update(&window).unwrap_or(false);
            if !silent_update_restore {
                // Kick off initial work and drain any concurrent cold-launch intents that arrived early.
                handle_intent(app.handle(), &state, initial_intent.clone());
            } else {
                let mut vis = state
                    .visibility
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                vis.policy.mark_shown(Instant::now());
                vis.ui_ready = true;
            }
            let buffered_intents = startup_intents_setup
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .mark_ready_and_drain();
            for buffered in buffered_intents {
                handle_intent(app.handle(), &state, buffered);
            }
            start_visibility_monitor(app.handle().clone());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            ui_ready,
            mark_interacted,
            queue_snapshot,
            stage_archives,
            remove_staged,
            clear_staged,
            extract_staged,
            enqueue_archives,
            test_archives,
            pause_job,
            resume_job,
            pause_all,
            resume_all,
            cancel_job,
            retry_job,
            remove_job,
            clear_finished,
            submit_password,
            submit_batch_password,
            skip_batch_passwords,
            touch_password_prompt_activity,
            resolve_conflict,
            get_settings,
            context_menu_status,
            file_associations_status,
            reapply_file_associations,
            open_default_apps_settings,
            save_settings,
            get_passwords,
            save_passwords,
            take_pending_browse,
            inspect_dropped_paths,
            browse_archive,
            open_archive_entry,
            preview_entry,
            extract_archive_entries,
            list_browse_places,
            browse_icon::browse_icon,
            list_browse_directory,
            reveal_in_explorer,
            open_path,
            open_data_folder,
            open_passwords_folder,
            move_data_location,
        ])
        .build(context)
        .expect("error while building Hodoku")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.fuzen_clear_notifications();
                if let Some(state) = app.try_state::<Arc<AppState>>() {
                    state.queue.shut_down();
                    state.session_passwords.clear_and_zeroize();
                    state.browse_temp.cleanup();
                }
            }
        });
}
