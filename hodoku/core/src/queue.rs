//! UI-free extraction queue with per-drive serialization, cross-drive parallelism, password
//! parking, interactive conflict waiting, pause/resume, cancel, speed/ETA estimation, and event
//! notifications.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::cancel::CancelToken;
use crate::drive_kind::{DriveDetector, SystemDriveDetector};
use crate::passwords::PasswordStore;
use crate::pause::PauseToken;
use crate::room::{self, DiskSpace, SystemDisks};
use crate::session_passwords::SessionPasswords;
use crate::settings::{DEFAULT_PASSWORD_PROMPT_TIMEOUT_SECS, MAX_DRIVE_CONCURRENCY};
use crate::unpack::{
    self, ArchiveSet, Conflict, ConflictAction, ConflictResolution, PreflightResult, Progress,
    Request, SelectiveRequest, UnpackError, UnpackPlace, UnpackProblem, is_supported_archive_path,
    recycle_archive_if_complete, sets_among, temp_work_folder_in,
};
use crate::window_delay::estimate_remaining_secs;
use crate::work_ledger::WorkLedger;

/// Minimum interval between emitted progress events during active extraction (~15 Hz).
const PROGRESS_THROTTLE: Duration = Duration::from_millis(65);

/// Bounded grace window waiting for active workers to cancel, wait for `7z.exe`, and remove their
/// temporary work folders on clean exit (kept comfortably inside `Publish-Portable.ps1`'s 15 s timeout).
pub const DEFAULT_SHUTDOWN_WAIT: Duration = Duration::from_secs(9);

pub type JobId = u64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConflictInfo {
    pub existing_path: String,
    pub name: String,
    pub incoming_is_dir: bool,
    pub existing_is_dir: bool,
}

impl From<&Conflict> for ConflictInfo {
    fn from(value: &Conflict) -> Self {
        Self {
            existing_path: value.existing_path.display().to_string(),
            name: value.name.clone(),
            incoming_is_dir: value.incoming_is_dir,
            existing_is_dir: value.existing_is_dir,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum JobStatus {
    Queued,
    Extracting,
    Paused,
    NeedsPassword {
        wrong_attempts: u32,
    },
    NeedsConflict {
        conflict: ConflictInfo,
    },
    Done {
        placed: String,
        files: usize,
        bytes: u64,
        skipped: Vec<String>,
        deleted: bool,
        password_used: bool,
    },
    Failed {
        problem: UnpackProblem,
        message: String,
    },
    Cancelled,
}

impl JobStatus {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            Self::Done { .. } | Self::Failed { .. } | Self::Cancelled
        )
    }

    pub fn is_active(&self) -> bool {
        matches!(self, Self::Queued | Self::Extracting | Self::Paused)
    }

    pub fn needs_attention(&self) -> bool {
        match self {
            Self::NeedsPassword { .. } | Self::NeedsConflict { .. } | Self::Failed { .. } => true,
            Self::Done { skipped, .. } => !skipped.is_empty(),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobSnapshot {
    #[serde(default)]
    pub test_only: bool,
    pub id: JobId,
    pub name: String,
    pub archive_path: String,
    pub parts_count: usize,
    pub format: String,
    pub drive: String,
    pub place: UnpackPlace,
    pub delete_after: bool,
    pub target_folder: Option<String>,
    pub status: JobStatus,
    pub progress: Progress,
    pub bytes_per_sec: f64,
    pub eta_seconds: Option<f64>,
    pub created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_count: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StagedArchive {
    pub archive_path: String,
    pub name: String,
    pub format: String,
    pub parts_count: usize,
    pub size_bytes: u64,
    pub folder: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpfrontPasswordPrompt {
    pub locked_job_ids: Vec<JobId>,
    pub locked_names: Vec<String>,
    pub held_unlocked_count: usize,
    pub wrong_attempts: u32,
    pub timeout_remaining_secs: Option<u32>,
    pub timeout_total_secs: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshot {
    pub staged: Vec<StagedArchive>,
    pub jobs: Vec<JobSnapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upfront_prompt: Option<UpfrontPasswordPrompt>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum QueueEvent {
    Snapshot(QueueSnapshot),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueResult {
    pub job_ids: Vec<JobId>,
    pub unsupported: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StageResult {
    pub added: usize,
    pub unsupported: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct AggregateStats {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: u64,
    pub files_total: u64,
    pub needs_attention: bool,
    pub all_finished: bool,
    pub all_succeeded_without_skips: bool,
}

struct ConflictWaiter {
    answer: Mutex<Option<Option<ConflictResolution>>>,
    ready: Condvar,
}

impl ConflictWaiter {
    fn new() -> Self {
        Self {
            answer: Mutex::new(None),
            ready: Condvar::new(),
        }
    }

    fn wait(&self, cancel: &CancelToken) -> Option<ConflictResolution> {
        let mut guard = self
            .answer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while guard.is_none() {
            if cancel.is_cancelled() {
                return None;
            }
            let (next, _) = self
                .ready
                .wait_timeout(guard, Duration::from_millis(50))
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard = next;
        }
        guard.take().flatten()
    }

    fn resolve(&self, resolution: Option<ConflictResolution>) {
        let mut guard = self
            .answer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *guard = Some(resolution);
        self.ready.notify_all();
    }
}

/// Selective extraction payload enqueued from the Archive Browser.
#[derive(Debug, Clone)]
pub struct SelectionSpec {
    pub entry_indices: Vec<u32>,
    pub entry_paths: Vec<String>,
    pub strip_prefix: Option<String>,
    pub expected_bytes: u64,
    pub expected_files: u64,
    pub cached_inner_tar: Option<PathBuf>,
    pub allow_partial: bool,
}

struct RunJobArgs {
    test_only: bool,
    job_id: JobId,
    set: ArchiveSet,
    place: UnpackPlace,
    delete_after: bool,
    target_folder: Option<PathBuf>,
    cancel: CancelToken,
    pause: PauseToken,
    pending_pw: Option<(String, bool)>,
    session_password: Option<String>,
    remembered_conflict: Option<ConflictAction>,
    selection: Option<SelectionSpec>,
}

struct JobEntry {
    set: ArchiveSet,
    drive: String,
    place: UnpackPlace,
    delete_after: bool,
    target_folder: Option<PathBuf>,
    snapshot: JobSnapshot,
    cancel: CancelToken,
    pause: PauseToken,
    pending_password: Option<(String, bool)>,
    session_password: Option<String>,
    wrong_attempts: u32,
    remembered_conflict: Option<ConflictAction>,
    conflict_waiter: Option<Arc<ConflictWaiter>>,
    selection: Option<SelectionSpec>,
}

struct UpfrontGate {
    locked_job_ids: Vec<JobId>,
    held_unlocked_job_ids: Vec<JobId>,
    wrong_attempts: u32,
    last_activity_at: Instant,
    timeout_secs: u32,
}

struct Inner {
    staged: Vec<(ArchiveSet, StagedArchive)>,
    jobs: Vec<JobEntry>,
    drive_queues: HashMap<String, VecDeque<JobId>>,
    active_drive_workers: HashMap<String, usize>,
    drive_concurrency: u8,
    upfront_gate: Option<UpfrontGate>,
    gate_timer_running: bool,
    password_prompt_timeout_secs: u32,
    shutting_down: bool,
}

pub struct ExtractionQueue {
    inner: Mutex<Inner>,
    workers_done: Condvar,
    next_id: AtomicU64,
    passwords: PasswordStore,
    session_passwords: Arc<SessionPasswords>,
    disks: Arc<dyn DiskSpace>,
    drive_detector: Arc<dyn DriveDetector>,
    seven_zip_path: Option<PathBuf>,
    work_ledger: Mutex<Option<Arc<WorkLedger>>>,
    on_event: Arc<dyn Fn(QueueEvent) + Send + Sync>,
    shut_down_flag: AtomicBool,
}

impl ExtractionQueue {
    pub fn new(
        passwords: PasswordStore,
        disks: Arc<dyn DiskSpace>,
        seven_zip_path: Option<PathBuf>,
        on_event: Arc<dyn Fn(QueueEvent) + Send + Sync>,
    ) -> Arc<Self> {
        Self::new_with_session_passwords(
            passwords,
            Arc::new(SessionPasswords::new()),
            disks,
            seven_zip_path,
            on_event,
        )
    }

    pub fn new_with_session_passwords(
        passwords: PasswordStore,
        session_passwords: Arc<SessionPasswords>,
        disks: Arc<dyn DiskSpace>,
        seven_zip_path: Option<PathBuf>,
        on_event: Arc<dyn Fn(QueueEvent) + Send + Sync>,
    ) -> Arc<Self> {
        Self::new_with_drive_detector(
            passwords,
            session_passwords,
            disks,
            Arc::new(SystemDriveDetector::default()),
            seven_zip_path,
            on_event,
        )
    }

    pub fn new_with_drive_detector(
        passwords: PasswordStore,
        session_passwords: Arc<SessionPasswords>,
        disks: Arc<dyn DiskSpace>,
        drive_detector: Arc<dyn DriveDetector>,
        seven_zip_path: Option<PathBuf>,
        on_event: Arc<dyn Fn(QueueEvent) + Send + Sync>,
    ) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(Inner {
                staged: Vec::new(),
                jobs: Vec::new(),
                drive_queues: HashMap::new(),
                active_drive_workers: HashMap::new(),
                drive_concurrency: 0,
                upfront_gate: None,
                gate_timer_running: false,
                password_prompt_timeout_secs: DEFAULT_PASSWORD_PROMPT_TIMEOUT_SECS,
                shutting_down: false,
            }),
            workers_done: Condvar::new(),
            next_id: AtomicU64::new(1),
            passwords,
            session_passwords,
            disks,
            drive_detector,
            seven_zip_path,
            work_ledger: Mutex::new(None),
            on_event,
            shut_down_flag: AtomicBool::new(false),
        })
    }

    pub fn open_default(
        on_event: Arc<dyn Fn(QueueEvent) + Send + Sync>,
    ) -> std::io::Result<Arc<Self>> {
        let passwords = PasswordStore::open_default()?;
        Ok(Self::new(passwords, Arc::new(SystemDisks), None, on_event))
    }

    pub fn open_default_with_session(
        session_passwords: Arc<SessionPasswords>,
        on_event: Arc<dyn Fn(QueueEvent) + Send + Sync>,
    ) -> std::io::Result<Arc<Self>> {
        let passwords = PasswordStore::open_default()?;
        Ok(Self::new_with_session_passwords(
            passwords,
            session_passwords,
            Arc::new(SystemDisks),
            None,
            on_event,
        ))
    }

    pub fn set_work_ledger(&self, ledger: Arc<WorkLedger>) {
        *self
            .work_ledger
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(ledger);
    }

    pub fn set_password_prompt_timeout_secs(&self, secs: u32) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.password_prompt_timeout_secs = secs;
        if let Some(gate) = inner.upfront_gate.as_mut() {
            gate.timeout_secs = secs;
        }
    }

    /// Updates per-drive extraction concurrency (`0` = Auto SSD/HDD detection; `1..=4` = fixed cap)
    /// and immediately spawns extra workers for any drive with queued work below the new cap.
    pub fn set_drive_concurrency(self: &Arc<Self>, concurrency: u8) {
        let clamped = concurrency.min(MAX_DRIVE_CONCURRENCY);
        let spawns = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner.drive_concurrency = clamped;
            if inner.shutting_down {
                Vec::new()
            } else {
                let drives: Vec<String> = inner
                    .drive_queues
                    .iter()
                    .filter(|(_, q)| !q.is_empty())
                    .map(|(d, _)| d.clone())
                    .collect();
                let mut to_spawn = Vec::new();
                for drive in drives {
                    let sample = sample_folder_for_drive(&inner, &drive);
                    let max_workers =
                        self.max_workers_for_drive(clamped, &drive, sample.as_deref());
                    let count = plan_drive_spawns(&mut inner, &drive, max_workers);
                    if count > 0 {
                        to_spawn.push((drive, count));
                    }
                }
                to_spawn
            }
        };
        for (drive, count) in spawns {
            for _ in 0..count {
                self.spawn_drive_worker(drive.clone());
            }
        }
    }

    fn max_workers_for_drive(
        &self,
        drive_concurrency: u8,
        drive: &str,
        sample_folder: Option<&Path>,
    ) -> usize {
        if drive_concurrency > 0 {
            return usize::from(drive_concurrency.min(MAX_DRIVE_CONCURRENCY));
        }
        let drive_root = format!(r"{drive}\");
        let target = sample_folder.unwrap_or_else(|| Path::new(&drive_root));
        self.drive_detector.detect(target).default_concurrency()
    }

    fn candidate_passwords(&self) -> Vec<String> {
        let saved = self.passwords.list().unwrap_or_default();
        self.session_passwords.combined_with(saved)
    }

    pub fn snapshot(&self) -> QueueSnapshot {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        build_snapshot(&inner)
    }

    pub fn aggregate_stats(&self) -> AggregateStats {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut stats = AggregateStats::default();
        if inner.jobs.is_empty() {
            return stats;
        }
        stats.all_finished = true;
        stats.all_succeeded_without_skips = true;
        for job in &inner.jobs {
            stats.bytes_done = stats
                .bytes_done
                .saturating_add(job.snapshot.progress.bytes_done);
            stats.bytes_total = stats
                .bytes_total
                .saturating_add(job.snapshot.progress.bytes_total);
            stats.files_done = stats
                .files_done
                .saturating_add(job.snapshot.progress.files_done);
            stats.files_total = stats
                .files_total
                .saturating_add(job.snapshot.progress.files_total);
            if job.snapshot.status.needs_attention() {
                stats.needs_attention = true;
            }
            if !job.snapshot.status.is_terminal() {
                stats.all_finished = false;
                stats.all_succeeded_without_skips = false;
            } else if !matches!(
                &job.snapshot.status,
                JobStatus::Done { skipped, .. } if skipped.is_empty()
            ) {
                stats.all_succeeded_without_skips = false;
            }
        }
        if inner.upfront_gate.is_some() {
            stats.needs_attention = true;
            stats.all_finished = false;
            stats.all_succeeded_without_skips = false;
        }
        stats
    }

    pub fn stage_paths(&self, paths: &[PathBuf]) -> StageResult {
        let mut unsupported = Vec::new();
        let mut valid_paths = Vec::new();
        for path in paths {
            if is_supported_archive_path(path) {
                valid_paths.push(path.clone());
            } else {
                unsupported.push(path.display().to_string());
            }
        }
        let sets = sets_among(&valid_paths);
        let mut added = 0;
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for set in sets {
                let first_path = set.first().map(Path::to_path_buf).unwrap_or_else(|| {
                    set.parts()
                        .next()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| set.folder().join(set.name()))
                });
                let key = first_path.to_string_lossy().to_lowercase();
                if inner
                    .staged
                    .iter()
                    .any(|(_, item)| item.archive_path.to_lowercase() == key)
                {
                    continue;
                }
                let size_bytes = set
                    .parts()
                    .map(|p| fs::metadata(p).map_or(0, |m| m.len()))
                    .sum();
                let item = StagedArchive {
                    archive_path: first_path.display().to_string(),
                    name: set.name(),
                    format: set.format.label().to_owned(),
                    parts_count: set.parts().count(),
                    size_bytes,
                    folder: set.folder().display().to_string(),
                };
                inner.staged.push((set, item));
                added += 1;
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
        StageResult { added, unsupported }
    }

    pub fn remove_staged(&self, archive_path: &str) {
        let target = archive_path.to_lowercase();
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner
                .staged
                .retain(|(_, item)| item.archive_path.to_lowercase() != target);
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    pub fn clear_staged(&self) {
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner.staged.clear();
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    pub fn extract_staged(
        self: &Arc<Self>,
        place: UnpackPlace,
        delete_after: bool,
        target_folder: Option<PathBuf>,
    ) -> Vec<JobId> {
        let staged_sets: Vec<ArchiveSet> = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner.staged.drain(..).map(|(set, _)| set).collect()
        };
        self.enqueue_sets(staged_sets, place, delete_after, target_folder, false)
    }

    pub fn enqueue_paths(
        self: &Arc<Self>,
        paths: &[PathBuf],
        place: UnpackPlace,
        delete_after: bool,
        target_folder: Option<PathBuf>,
    ) -> EnqueueResult {
        let mut unsupported = Vec::new();
        let mut valid_paths = Vec::new();
        for path in paths {
            if is_supported_archive_path(path) {
                valid_paths.push(path.clone());
            } else {
                unsupported.push(path.display().to_string());
            }
        }
        let sets = sets_among(&valid_paths);
        let job_ids = self.enqueue_sets(sets, place, delete_after, target_folder, false);
        EnqueueResult {
            job_ids,
            unsupported,
        }
    }

    pub fn enqueue_tests(self: &Arc<Self>, paths: &[PathBuf]) -> Vec<JobId> {
        self.enqueue_sets(sets_among(paths), UnpackPlace::Smart, false, None, true)
    }

    fn enqueue_sets(
        self: &Arc<Self>,
        sets: Vec<ArchiveSet>,
        place: UnpackPlace,
        delete_after: bool,
        target_folder: Option<PathBuf>,
        test_only: bool,
    ) -> Vec<JobId> {
        let mut job_ids = Vec::new();
        let mut preflight_targets: Vec<(JobId, ArchiveSet, CancelToken)> = Vec::new();
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if inner.shutting_down {
                return job_ids;
            }
            let now = now_ms();
            for set in sets {
                let first_path = set.first().map(Path::to_path_buf).unwrap_or_else(|| {
                    set.parts()
                        .next()
                        .map(Path::to_path_buf)
                        .unwrap_or_else(|| set.folder().join(set.name()))
                });
                let norm_archive = normalize_path_key(&first_path.display().to_string());
                let norm_target = target_folder
                    .as_ref()
                    .map(|p| normalize_path_key(&p.display().to_string()));
                if let Some(existing) = inner.jobs.iter().find(|job| {
                    job.selection.is_none()
                        && job.snapshot.test_only == test_only
                        && normalize_path_key(&job.snapshot.archive_path) == norm_archive
                        && job.place == place
                        && job.delete_after == delete_after
                        && job
                            .target_folder
                            .as_ref()
                            .map(|p| normalize_path_key(&p.display().to_string()))
                            == norm_target
                        && (!job.snapshot.status.is_terminal()
                            || now.saturating_sub(job.snapshot.created_ms) <= 3_000)
                }) {
                    job_ids.push(existing.snapshot.id);
                    continue;
                }
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                let dest = target_folder.as_deref().unwrap_or_else(|| set.folder());
                let drive = room::drive_name(dest);
                let cancel = CancelToken::new();
                let snapshot = JobSnapshot {
                    test_only,
                    id,
                    name: set.name(),
                    archive_path: first_path.display().to_string(),
                    parts_count: set.parts().count(),
                    format: set.format.label().to_owned(),
                    drive: drive.clone(),
                    place,
                    delete_after,
                    target_folder: target_folder.as_ref().map(|p| p.display().to_string()),
                    status: JobStatus::Queued,
                    progress: Progress::default(),
                    bytes_per_sec: 0.0,
                    eta_seconds: None,
                    created_ms: now,
                    selected_count: None,
                };
                inner.jobs.push(JobEntry {
                    set: set.clone(),
                    drive,
                    place,
                    delete_after,
                    target_folder: target_folder.clone(),
                    snapshot,
                    cancel: cancel.clone(),
                    pause: PauseToken::new(),
                    pending_password: None,
                    session_password: None,
                    wrong_attempts: 0,
                    remembered_conflict: None,
                    conflict_waiter: None,
                    selection: None,
                });
                preflight_targets.push((id, set, cancel));
                job_ids.push(id);
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
        if !preflight_targets.is_empty() {
            let queue = Arc::clone(self);
            thread::spawn(move || {
                queue.run_preflight_batch(preflight_targets);
            });
        }
        job_ids
    }

    fn run_preflight_batch(self: &Arc<Self>, targets: Vec<(JobId, ArchiveSet, CancelToken)>) {
        let candidates = self.candidate_passwords();
        let saved_set: HashSet<String> = self
            .passwords
            .list()
            .unwrap_or_default()
            .into_iter()
            .collect();

        let mut unlocked_ids = Vec::new();
        let mut unlocked_pws: HashMap<JobId, Option<String>> = HashMap::new();
        let mut unlocked_estimates: HashMap<JobId, (Option<u64>, Option<u64>)> = HashMap::new();
        let mut locked_ids = Vec::new();

        for (job_id, set, cancel) in targets {
            if self.shut_down_flag.load(Ordering::SeqCst) || cancel.is_cancelled() {
                continue;
            }
            match unpack::preflight_password(
                &set,
                &candidates,
                self.seven_zip_path.as_deref(),
                &cancel,
            ) {
                PreflightResult::Ready {
                    used_password,
                    estimated_bytes,
                    estimated_files,
                } => {
                    if let Some(ref pw) = used_password
                        && saved_set.contains(pw)
                    {
                        let _ = self.passwords.record_used(pw);
                    }
                    unlocked_ids.push(job_id);
                    unlocked_pws.insert(job_id, used_password);
                    unlocked_estimates.insert(job_id, (estimated_bytes, estimated_files));
                }
                PreflightResult::NeedsPassword { .. } => {
                    locked_ids.push(job_id);
                }
                PreflightResult::PassThrough => {
                    unlocked_ids.push(job_id);
                }
            }
        }

        let mut drives_to_spawn = Vec::new();
        let mut start_timer = false;
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if inner.shutting_down {
                return;
            }

            let mut live_unlocked = Vec::new();
            for id in unlocked_ids {
                if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == id) {
                    if job.cancel.is_cancelled()
                        || !matches!(job.snapshot.status, JobStatus::Queued)
                    {
                        continue;
                    }
                    if let Some(pw) = unlocked_pws.remove(&id).flatten() {
                        job.session_password = Some(pw);
                    }
                    if let Some((Some(bytes), Some(files))) = unlocked_estimates.get(&id).copied() {
                        job.snapshot.progress.bytes_total = bytes;
                        job.snapshot.progress.files_total = files;
                    }
                    live_unlocked.push(id);
                }
            }

            let live_locked: Vec<JobId> = locked_ids
                .into_iter()
                .filter(|&id| {
                    inner.jobs.iter().any(|j| {
                        j.snapshot.id == id
                            && !j.cancel.is_cancelled()
                            && matches!(j.snapshot.status, JobStatus::Queued)
                    })
                })
                .collect();

            if live_locked.is_empty() && inner.upfront_gate.is_none() {
                sort_job_ids_sjf(&inner, &mut live_unlocked);
                let mut affected_drives = Vec::new();
                for id in live_unlocked {
                    if let Some(drive) = push_job_to_drive_queue(&mut inner, id, false)
                        && !affected_drives.contains(&drive)
                    {
                        affected_drives.push(drive);
                    }
                }
                let cap = inner.drive_concurrency;
                for drive in affected_drives {
                    let sample = sample_folder_for_drive(&inner, &drive);
                    let max_workers = self.max_workers_for_drive(cap, &drive, sample.as_deref());
                    let count = plan_drive_spawns(&mut inner, &drive, max_workers);
                    if count > 0 {
                        drives_to_spawn.push((drive, count));
                    }
                }
            } else {
                let timeout = inner.password_prompt_timeout_secs;
                let gate = inner.upfront_gate.get_or_insert_with(|| UpfrontGate {
                    locked_job_ids: Vec::new(),
                    held_unlocked_job_ids: Vec::new(),
                    wrong_attempts: 0,
                    last_activity_at: Instant::now(),
                    timeout_secs: timeout,
                });
                gate.timeout_secs = timeout;
                gate.last_activity_at = Instant::now();
                for id in live_locked {
                    if !gate.locked_job_ids.contains(&id) {
                        gate.locked_job_ids.push(id);
                    }
                }
                for id in live_unlocked {
                    if !gate.held_unlocked_job_ids.contains(&id) {
                        gate.held_unlocked_job_ids.push(id);
                    }
                }
                if !inner.gate_timer_running && timeout > 0 {
                    inner.gate_timer_running = true;
                    start_timer = true;
                }
            }
            build_snapshot(&inner)
        };

        self.emit_snapshot(snapshot);
        for (drive, count) in drives_to_spawn {
            for _ in 0..count {
                self.spawn_drive_worker(drive.clone());
            }
        }
        if start_timer {
            self.spawn_gate_timer();
        }
    }

    fn spawn_gate_timer(self: &Arc<Self>) {
        let queue = Arc::clone(self);
        thread::spawn(move || {
            loop {
                thread::sleep(Duration::from_millis(500));
                if queue.shut_down_flag.load(Ordering::SeqCst) {
                    return;
                }
                let (timed_out, snap_to_emit) = {
                    let mut inner = queue
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let Some(gate) = inner.upfront_gate.as_ref() else {
                        inner.gate_timer_running = false;
                        return;
                    };
                    if gate.timeout_secs == 0 {
                        inner.gate_timer_running = false;
                        return;
                    }
                    let elapsed = gate.last_activity_at.elapsed().as_secs_f64();
                    if elapsed >= f64::from(gate.timeout_secs) {
                        (true, None)
                    } else {
                        (false, Some(build_snapshot(&inner)))
                    }
                };
                if timed_out {
                    queue.skip_batch_passwords();
                    let mut inner = queue
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    inner.gate_timer_running = false;
                    return;
                }
                if let Some(snap) = snap_to_emit {
                    queue.emit_snapshot(snap);
                }
            }
        });
    }

    /// Resets the upfront batch password prompt's inactivity countdown.
    pub fn touch_password_prompt_activity(&self) {
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(gate) = inner.upfront_gate.as_mut() else {
                return;
            };
            gate.last_activity_at = Instant::now();
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    /// Stores `password` in RAM for the session, tests it against every locked archive in the
    /// upfront batch gate (and any parked `NeedsPassword` jobs), saves it to disk only when
    /// `save_for_future` is true and it unlocked at least one archive, and releases unlocked work.
    pub fn submit_batch_password(self: &Arc<Self>, password: String, save_for_future: bool) {
        if password.is_empty() {
            return;
        }
        self.session_passwords.add(&password);

        let to_test: Vec<(JobId, ArchiveSet, CancelToken, bool)> = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(gate) = inner.upfront_gate.as_mut() {
                gate.last_activity_at = Instant::now();
            }
            let mut list = Vec::new();
            if let Some(gate) = &inner.upfront_gate {
                for &id in &gate.locked_job_ids {
                    if let Some(job) = inner.jobs.iter().find(|j| j.snapshot.id == id)
                        && !job.cancel.is_cancelled()
                    {
                        list.push((id, job.set.clone(), job.cancel.clone(), true));
                    }
                }
            }
            for job in &inner.jobs {
                if matches!(job.snapshot.status, JobStatus::NeedsPassword { .. })
                    && !job.cancel.is_cancelled()
                    && !list.iter().any(|(id, ..)| *id == job.snapshot.id)
                {
                    list.push((job.snapshot.id, job.set.clone(), job.cancel.clone(), false));
                }
            }
            list
        };

        let mut unlocked_gate_ids = Vec::new();
        let mut unlocked_parked_ids = Vec::new();
        let candidate = [password.clone()];
        for (id, set, cancel, is_gate) in to_test {
            if matches!(
                unpack::preflight_password(
                    &set,
                    &candidate,
                    self.seven_zip_path.as_deref(),
                    &cancel
                ),
                PreflightResult::Ready { .. }
            ) {
                if is_gate {
                    unlocked_gate_ids.push(id);
                } else {
                    unlocked_parked_ids.push(id);
                }
            }
        }

        let unlocked_any = !unlocked_gate_ids.is_empty() || !unlocked_parked_ids.is_empty();
        if save_for_future && unlocked_any {
            let _ = self.passwords.record_used(&password);
        }

        let mut drives_to_spawn = Vec::new();
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);

            let mut affected_drives = Vec::new();
            for id in unlocked_parked_ids {
                if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == id) {
                    job.session_password = Some(password.clone());
                    job.cancel = CancelToken::new();
                    job.pause = PauseToken::new();
                    job.snapshot.status = JobStatus::Queued;
                }
                if let Some(drive) = push_job_to_drive_queue(&mut inner, id, true)
                    && !affected_drives.contains(&drive)
                {
                    affected_drives.push(drive);
                }
            }

            if let Some(mut gate) = inner.upfront_gate.take() {
                for id in &unlocked_gate_ids {
                    if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == *id) {
                        job.session_password = Some(password.clone());
                    }
                    gate.locked_job_ids.retain(|&x| x != *id);
                    if !gate.held_unlocked_job_ids.contains(id) {
                        gate.held_unlocked_job_ids.push(*id);
                    }
                }
                if gate.locked_job_ids.is_empty() {
                    let mut held = gate.held_unlocked_job_ids;
                    sort_job_ids_sjf(&inner, &mut held);
                    for id in held {
                        if let Some(drive) = push_job_to_drive_queue(&mut inner, id, false)
                            && !affected_drives.contains(&drive)
                        {
                            affected_drives.push(drive);
                        }
                    }
                } else {
                    if unlocked_gate_ids.is_empty() {
                        gate.wrong_attempts = gate.wrong_attempts.saturating_add(1);
                    }
                    gate.last_activity_at = Instant::now();
                    inner.upfront_gate = Some(gate);
                }
            }

            let cap = inner.drive_concurrency;
            for drive in affected_drives {
                let sample = sample_folder_for_drive(&inner, &drive);
                let max_workers = self.max_workers_for_drive(cap, &drive, sample.as_deref());
                let count = plan_drive_spawns(&mut inner, &drive, max_workers);
                if count > 0 {
                    drives_to_spawn.push((drive, count));
                }
            }

            build_snapshot(&inner)
        };

        self.emit_snapshot(snapshot);
        for (drive, count) in drives_to_spawn {
            for _ in 0..count {
                self.spawn_drive_worker(drive.clone());
            }
        }
    }

    /// Releases all unlocked jobs held in the upfront password gate and pushes remaining locked
    /// archives to the back of the queue as `NeedsPassword`.
    pub fn skip_batch_passwords(self: &Arc<Self>) {
        let mut drives_to_spawn = Vec::new();
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(gate) = inner.upfront_gate.take() else {
                return;
            };

            let mut moved_locked = Vec::new();
            let mut kept = Vec::new();
            for mut job in inner.jobs.drain(..) {
                if gate.locked_job_ids.contains(&job.snapshot.id) && !job.cancel.is_cancelled() {
                    job.snapshot.status = JobStatus::NeedsPassword { wrong_attempts: 0 };
                    moved_locked.push(job);
                } else {
                    kept.push(job);
                }
            }
            kept.extend(moved_locked);
            inner.jobs = kept;

            let mut held = gate.held_unlocked_job_ids;
            sort_job_ids_sjf(&inner, &mut held);
            let mut affected_drives = Vec::new();
            for id in held {
                if let Some(drive) = push_job_to_drive_queue(&mut inner, id, false)
                    && !affected_drives.contains(&drive)
                {
                    affected_drives.push(drive);
                }
            }
            let cap = inner.drive_concurrency;
            for drive in affected_drives {
                let sample = sample_folder_for_drive(&inner, &drive);
                let max_workers = self.max_workers_for_drive(cap, &drive, sample.as_deref());
                let count = plan_drive_spawns(&mut inner, &drive, max_workers);
                if count > 0 {
                    drives_to_spawn.push((drive, count));
                }
            }
            build_snapshot(&inner)
        };

        self.emit_snapshot(snapshot);
        for (drive, count) in drives_to_spawn {
            for _ in 0..count {
                self.spawn_drive_worker(drive.clone());
            }
        }
    }

    /// Enqueues a selective extraction job for items picked in the Archive Browser.
    pub fn enqueue_selected(
        self: &Arc<Self>,
        set: ArchiveSet,
        selection: SelectionSpec,
        selected_display_count: usize,
        target_folder: PathBuf,
        initial_password: Option<String>,
    ) -> JobId {
        let mut drive_to_spawn = None;
        let (job_id, snapshot) = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let id = self.next_id.fetch_add(1, Ordering::Relaxed);
            if inner.shutting_down {
                return id;
            }
            let first_path = set.first().map(Path::to_path_buf).unwrap_or_else(|| {
                set.parts()
                    .next()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| set.folder().join(set.name()))
            });
            let drive = room::drive_name(&target_folder);
            let snapshot = JobSnapshot {
                test_only: false,
                id,
                name: set.name(),
                archive_path: first_path.display().to_string(),
                parts_count: set.parts().count(),
                format: set.format.label().to_owned(),
                drive: drive.clone(),
                place: UnpackPlace::InPlace,
                delete_after: false,
                target_folder: Some(target_folder.display().to_string()),
                status: JobStatus::Queued,
                progress: Progress {
                    bytes_done: 0,
                    bytes_total: selection.expected_bytes,
                    files_done: 0,
                    files_total: selection.expected_files,
                },
                bytes_per_sec: 0.0,
                eta_seconds: None,
                created_ms: now_ms(),
                selected_count: Some(selected_display_count),
            };
            inner.jobs.push(JobEntry {
                set,
                drive: drive.clone(),
                place: UnpackPlace::InPlace,
                delete_after: false,
                target_folder: Some(target_folder),
                snapshot,
                cancel: CancelToken::new(),
                pause: PauseToken::new(),
                pending_password: None,
                session_password: initial_password,
                wrong_attempts: 0,
                remembered_conflict: None,
                conflict_waiter: None,
                selection: Some(selection),
            });
            inner
                .drive_queues
                .entry(drive.clone())
                .or_default()
                .push_back(id);
            let cap = inner.drive_concurrency;
            let sample = sample_folder_for_drive(&inner, &drive);
            let max_workers = self.max_workers_for_drive(cap, &drive, sample.as_deref());
            let count = plan_drive_spawns(&mut inner, &drive, max_workers);
            if count > 0 {
                drive_to_spawn = Some((drive, count));
            }
            (id, build_snapshot(&inner))
        };
        self.emit_snapshot(snapshot);
        if let Some((drive, count)) = drive_to_spawn {
            for _ in 0..count {
                self.spawn_drive_worker(drive.clone());
            }
        }
        job_id
    }

    pub fn submit_password(
        self: &Arc<Self>,
        job_id: JobId,
        password: String,
        save_for_future: bool,
    ) {
        if !password.is_empty() {
            self.session_passwords.add(&password);
        }
        let mut drive_to_spawn = None;
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id) else {
                return;
            };
            if !matches!(job.snapshot.status, JobStatus::NeedsPassword { .. }) {
                return;
            }
            let drive = job.drive.clone();
            job.pending_password = Some((password, save_for_future));
            job.cancel = CancelToken::new();
            job.pause = PauseToken::new();
            job.snapshot.status = JobStatus::Queued;
            inner
                .drive_queues
                .entry(drive.clone())
                .or_default()
                .push_front(job_id);
            let cap = inner.drive_concurrency;
            let sample = sample_folder_for_drive(&inner, &drive);
            let max_workers = self.max_workers_for_drive(cap, &drive, sample.as_deref());
            let count = plan_drive_spawns(&mut inner, &drive, max_workers);
            if count > 0 {
                drive_to_spawn = Some((drive, count));
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
        if let Some((drive, count)) = drive_to_spawn {
            for _ in 0..count {
                self.spawn_drive_worker(drive.clone());
            }
        }
    }

    pub fn resolve_conflict(&self, job_id: JobId, resolution: Option<ConflictResolution>) {
        let waiter = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id) else {
                return;
            };
            if let Some(res) = resolution
                && res.apply_to_all
            {
                job.remembered_conflict = Some(res.action);
            }
            job.conflict_waiter.take()
        };
        if let Some(waiter) = waiter {
            waiter.resolve(resolution);
        }
    }

    pub fn pause_job(&self, job_id: JobId) {
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id)
                && matches!(job.snapshot.status, JobStatus::Extracting)
            {
                job.pause.pause();
                job.snapshot.status = JobStatus::Paused;
                job.snapshot.bytes_per_sec = 0.0;
                job.snapshot.eta_seconds = None;
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    pub fn resume_job(&self, job_id: JobId) {
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id)
                && matches!(job.snapshot.status, JobStatus::Paused)
            {
                job.pause.resume();
                job.snapshot.status = JobStatus::Extracting;
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    pub fn pause_all(&self) {
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for job in &mut inner.jobs {
                if matches!(job.snapshot.status, JobStatus::Extracting) {
                    job.pause.pause();
                    job.snapshot.status = JobStatus::Paused;
                    job.snapshot.bytes_per_sec = 0.0;
                    job.snapshot.eta_seconds = None;
                }
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    pub fn resume_all(&self) {
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            for job in &mut inner.jobs {
                if matches!(job.snapshot.status, JobStatus::Paused) {
                    job.pause.resume();
                    job.snapshot.status = JobStatus::Extracting;
                }
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    pub fn cancel_job(&self, job_id: JobId) {
        let mut waiter_to_cancel = None;
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut drive_to_prune = None;
            if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id) {
                job.cancel.cancel();
                job.pause.resume();
                waiter_to_cancel = job.conflict_waiter.take();
                match job.snapshot.status {
                    JobStatus::Queued | JobStatus::NeedsPassword { .. } => {
                        drive_to_prune = Some(job.drive.clone());
                        job.snapshot.status = JobStatus::Cancelled;
                        job.snapshot.bytes_per_sec = 0.0;
                        job.snapshot.eta_seconds = None;
                    }
                    JobStatus::Extracting | JobStatus::Paused | JobStatus::NeedsConflict { .. } => {
                        job.snapshot.status = JobStatus::Cancelled;
                        job.snapshot.bytes_per_sec = 0.0;
                        job.snapshot.eta_seconds = None;
                    }
                    _ => {}
                }
            }
            if let Some(drive) = drive_to_prune
                && let Some(queue) = inner.drive_queues.get_mut(&drive)
            {
                queue.retain(|&id| id != job_id);
            }
            if let Some(gate) = inner.upfront_gate.as_mut() {
                gate.locked_job_ids.retain(|&id| id != job_id);
                gate.held_unlocked_job_ids.retain(|&id| id != job_id);
            }
            build_snapshot(&inner)
        };
        if let Some(waiter) = waiter_to_cancel {
            waiter.resolve(None);
        }
        self.emit_snapshot(snapshot);
    }

    pub fn retry_job(self: &Arc<Self>, job_id: JobId) {
        let mut drive_to_spawn = None;
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id) else {
                return;
            };
            if !matches!(
                job.snapshot.status,
                JobStatus::Failed { .. } | JobStatus::Cancelled
            ) {
                return;
            }
            let drive = job.drive.clone();
            job.cancel = CancelToken::new();
            job.pause = PauseToken::new();
            job.remembered_conflict = None;
            job.snapshot.status = JobStatus::Queued;
            job.snapshot.progress = Progress::default();
            job.snapshot.bytes_per_sec = 0.0;
            job.snapshot.eta_seconds = None;
            inner
                .drive_queues
                .entry(drive.clone())
                .or_default()
                .push_front(job_id);
            let cap = inner.drive_concurrency;
            let sample = sample_folder_for_drive(&inner, &drive);
            let max_workers = self.max_workers_for_drive(cap, &drive, sample.as_deref());
            let count = plan_drive_spawns(&mut inner, &drive, max_workers);
            if count > 0 {
                drive_to_spawn = Some((drive, count));
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
        if let Some((drive, count)) = drive_to_spawn {
            for _ in 0..count {
                self.spawn_drive_worker(drive.clone());
            }
        }
    }

    pub fn remove_job(&self, job_id: JobId) {
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner
                .jobs
                .retain(|j| !(j.snapshot.id == job_id && j.snapshot.status.is_terminal()));
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    pub fn clear_finished(&self) {
        let snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner.jobs.retain(|j| !j.snapshot.status.is_terminal());
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
    }

    pub fn shut_down(&self) {
        let _ = self.shut_down_with_timeout(DEFAULT_SHUTDOWN_WAIT);
    }

    /// Cancels all active jobs, wakes any conflict waiters, and waits up to `timeout` for active
    /// drive worker threads (and their `WorkDirGuard` directory cleanups) to finish.
    /// Returns `true` if all active workers exited before the deadline.
    pub fn shut_down_with_timeout(&self, timeout: Duration) -> bool {
        self.shut_down_flag.store(true, Ordering::SeqCst);
        let mut waiters = Vec::new();
        {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner.shutting_down = true;
            for job in &mut inner.jobs {
                job.cancel.cancel();
                job.pause.resume();
                if let Some(waiter) = job.conflict_waiter.take() {
                    waiters.push(waiter);
                }
            }
            inner.drive_queues.clear();
        }
        for waiter in waiters {
            waiter.resolve(None);
        }

        let deadline = Instant::now() + timeout;
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while !inner.active_drive_workers.is_empty() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            let (next, wait_result) = self
                .workers_done
                .wait_timeout(inner, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            inner = next;
            if wait_result.timed_out() && !inner.active_drive_workers.is_empty() {
                return false;
            }
        }
        true
    }

    fn emit_snapshot(&self, snapshot: QueueSnapshot) {
        if self.shut_down_flag.load(Ordering::SeqCst) {
            return;
        }
        (self.on_event)(QueueEvent::Snapshot(snapshot));
    }

    fn spawn_drive_worker(self: &Arc<Self>, drive: String) {
        let queue = Arc::clone(self);
        thread::spawn(move || {
            struct WorkerGuard<'a> {
                queue: &'a ExtractionQueue,
                drive: &'a str,
            }
            impl Drop for WorkerGuard<'_> {
                fn drop(&mut self) {
                    let mut inner = self
                        .queue
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if let Some(count) = inner.active_drive_workers.get_mut(self.drive) {
                        *count = count.saturating_sub(1);
                        if *count == 0 {
                            inner.active_drive_workers.remove(self.drive);
                        }
                    }
                    self.queue.workers_done.notify_all();
                }
            }
            let _guard = WorkerGuard {
                queue: &queue,
                drive: &drive,
            };

            loop {
                if queue.shut_down_flag.load(Ordering::SeqCst) {
                    return;
                }

                let next = {
                    let mut inner = queue
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let job_id = inner
                        .drive_queues
                        .get_mut(&drive)
                        .and_then(VecDeque::pop_front);
                    let Some(job_id) = job_id else {
                        return;
                    };
                    let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id) else {
                        continue;
                    };
                    if job.cancel.is_cancelled() {
                        continue;
                    }
                    job.snapshot.status = JobStatus::Extracting;
                    let pending_pw = job.pending_password.take();
                    let args = RunJobArgs {
                        test_only: job.snapshot.test_only,
                        job_id,
                        set: job.set.clone(),
                        place: job.place,
                        delete_after: job.delete_after,
                        target_folder: job.target_folder.clone(),
                        cancel: job.cancel.clone(),
                        pause: job.pause.clone(),
                        pending_pw,
                        session_password: job.session_password.clone(),
                        remembered_conflict: job.remembered_conflict,
                        selection: job.selection.clone(),
                    };
                    let snap = build_snapshot(&inner);
                    (args, snap)
                };

                let (args, snap) = next;
                queue.emit_snapshot(snap);

                queue.run_job(args);
            }
        });
    }

    fn run_job(&self, args: RunJobArgs) {
        let RunJobArgs {
            test_only,
            job_id,
            set,
            place,
            delete_after,
            target_folder,
            cancel,
            pause,
            pending_pw,
            session_password,
            mut remembered_conflict,
            selection,
        } = args;
        let set = &set;
        let target_folder = target_folder.as_deref();
        let cancel = &cancel;
        let pause = &pause;
        let remembered_conflict = &mut remembered_conflict;
        let mut candidates = Vec::new();
        let mut user_supplied_pw: Option<(String, bool)> = None;
        if let Some((pw, save)) = pending_pw {
            user_supplied_pw = Some((pw.clone(), save));
            candidates.push(pw);
        } else {
            if let Some(pw) = session_password {
                candidates.push(pw);
            }
            for pw in self.candidate_passwords() {
                if !candidates.contains(&pw) {
                    candidates.push(pw);
                }
            }
        }

        let target = target_folder.unwrap_or_else(|| set.folder());
        let work_folder = temp_work_folder_in(target);
        let allow_parallel_zip = self.drive_detector.detect(target).allow_parallel_zip();

        let started_at = Instant::now();
        let mut last_emit = Instant::now() - PROGRESS_THROTTLE;

        let mut on_progress = |progress: Progress| {
            let now = Instant::now();
            let finished_bytes =
                progress.bytes_total > 0 && progress.bytes_done >= progress.bytes_total;
            if !finished_bytes && now.saturating_duration_since(last_emit) < PROGRESS_THROTTLE {
                return;
            }
            last_emit = now;
            let elapsed = now.saturating_duration_since(started_at).as_secs_f64();
            let speed = if elapsed > 0.05 {
                progress.bytes_done as f64 / elapsed
            } else {
                0.0
            };
            let eta = estimate_remaining_secs(
                elapsed,
                progress.bytes_done,
                progress.bytes_total,
                progress.files_done,
                progress.files_total,
            );
            let snapshot = {
                let mut inner = self
                    .inner
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id) {
                    job.snapshot.progress = progress;
                    job.snapshot.bytes_per_sec = speed;
                    job.snapshot.eta_seconds = eta;
                }
                build_snapshot(&inner)
            };
            self.emit_snapshot(snapshot);
        };

        let mut on_conflict = |conflict: &Conflict| -> Option<ConflictResolution> {
            if let Some(action) = *remembered_conflict {
                return Some(ConflictResolution {
                    action,
                    apply_to_all: true,
                });
            }
            let waiter = Arc::new(ConflictWaiter::new());
            let snapshot = {
                let mut inner = self
                    .inner
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let job = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id)?;
                if job.cancel.is_cancelled() {
                    return None;
                }
                job.conflict_waiter = Some(Arc::clone(&waiter));
                job.snapshot.status = JobStatus::NeedsConflict {
                    conflict: ConflictInfo::from(conflict),
                };
                job.snapshot.bytes_per_sec = 0.0;
                job.snapshot.eta_seconds = None;
                build_snapshot(&inner)
            };
            self.emit_snapshot(snapshot);

            let answer = waiter.wait(cancel);
            if let Some(res) = answer
                && res.apply_to_all
            {
                *remembered_conflict = Some(res.action);
            }
            if answer.is_some() {
                let snap = {
                    let mut inner = self
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id) {
                        job.snapshot.status = if job.pause.is_paused() {
                            JobStatus::Paused
                        } else {
                            JobStatus::Extracting
                        };
                    }
                    build_snapshot(&inner)
                };
                self.emit_snapshot(snap);
            }
            answer
        };

        let work_ledger = self
            .work_ledger
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();

        let outcome = if test_only {
            unpack::test_archive(
                set,
                &candidates,
                self.seven_zip_path.as_deref(),
                cancel,
                pause,
                &mut on_progress,
            )
        } else if let Some(sel) = &selection {
            let selective = SelectiveRequest {
                set,
                passwords: &candidates,
                entry_indices: &sel.entry_indices,
                entry_paths: &sel.entry_paths,
                strip_prefix: sel.strip_prefix.as_deref(),
                expected_bytes: sel.expected_bytes,
                expected_files: sel.expected_files,
                cached_inner_tar: sel.cached_inner_tar.as_deref(),
                target_folder: target,
                work_folder: &work_folder,
                disks: self.disks.as_ref(),
                cancel,
                pause,
                seven_zip_path: self.seven_zip_path.as_deref(),
                allow_parallel_zip,
                allow_partial: sel.allow_partial,
                work_ledger: work_ledger.as_deref(),
            };
            unpack::unpack_selected(&selective, &mut on_progress, &mut on_conflict)
        } else {
            let request = Request {
                set,
                passwords: &candidates,
                place,
                target_folder,
                work_folder: &work_folder,
                disks: self.disks.as_ref(),
                cancel,
                pause,
                seven_zip_path: self.seven_zip_path.as_deref(),
                allow_parallel_zip,
                work_ledger: work_ledger.as_deref(),
            };
            unpack::unpack(&request, &mut on_progress, &mut on_conflict)
        };

        let final_snapshot = {
            let mut inner = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(job) = inner.jobs.iter_mut().find(|j| j.snapshot.id == job_id) {
                job.conflict_waiter = None;
                job.snapshot.bytes_per_sec = 0.0;
                job.snapshot.eta_seconds = None;
                match outcome {
                    Ok(unpacked) => {
                        if let Some(used_pw) = &unpacked.used_password {
                            let should_save = match &user_supplied_pw {
                                Some((_, save)) => *save,
                                None => self
                                    .passwords
                                    .list()
                                    .is_ok_and(|saved| saved.contains(used_pw)),
                            };
                            if should_save {
                                let _ = self.passwords.record_used(used_pw);
                            }
                        }
                        let deleted = if delete_after && !test_only {
                            recycle_archive_if_complete(set, &unpacked).unwrap_or(false)
                        } else {
                            false
                        };
                        job.snapshot.progress = Progress {
                            bytes_done: unpacked.bytes,
                            bytes_total: unpacked.bytes,
                            files_done: unpacked.file_count,
                            files_total: unpacked.file_count,
                        };
                        job.snapshot.status = JobStatus::Done {
                            placed: unpacked.placed.display().to_string(),
                            files: if test_only {
                                unpacked.file_count as usize
                            } else {
                                unpacked.files.len()
                            },
                            bytes: unpacked.bytes,
                            skipped: unpacked.skipped,
                            deleted,
                            password_used: unpacked.used_password.is_some(),
                        };
                    }
                    Err(UnpackError::Cancelled) => {
                        job.snapshot.status = JobStatus::Cancelled;
                    }
                    Err(UnpackError::Problem(
                        UnpackProblem::NeedsPassword | UnpackProblem::WrongPassword { .. },
                    )) => {
                        if user_supplied_pw.is_some() {
                            job.wrong_attempts = job.wrong_attempts.saturating_add(1);
                        }
                        job.snapshot.status = JobStatus::NeedsPassword {
                            wrong_attempts: job.wrong_attempts,
                        };
                    }
                    Err(UnpackError::Problem(problem)) => {
                        let message = problem.to_string();
                        job.snapshot.status = JobStatus::Failed { problem, message };
                    }
                }
            }
            build_snapshot(&inner)
        };

        self.emit_snapshot(final_snapshot);
    }
}

fn push_job_to_drive_queue(inner: &mut Inner, job_id: JobId, front: bool) -> Option<String> {
    let drive = inner
        .jobs
        .iter()
        .find(|j| j.snapshot.id == job_id && !j.cancel.is_cancelled())?
        .drive
        .clone();
    let queue = inner.drive_queues.entry(drive.clone()).or_default();
    if !queue.contains(&job_id) {
        if front {
            queue.push_front(job_id);
        } else {
            queue.push_back(job_id);
        }
    }
    Some(drive)
}

fn plan_drive_spawns(inner: &mut Inner, drive: &str, max_workers: usize) -> usize {
    let queued = inner.drive_queues.get(drive).map_or(0, VecDeque::len);
    let active = inner.active_drive_workers.get(drive).copied().unwrap_or(0);
    let target = active.saturating_add(queued).min(max_workers);
    if active < target {
        inner.active_drive_workers.insert(drive.to_owned(), target);
        target - active
    } else {
        0
    }
}

fn sample_folder_for_drive(inner: &Inner, drive: &str) -> Option<PathBuf> {
    let first_id = inner.drive_queues.get(drive)?.front().copied()?;
    let job = inner.jobs.iter().find(|j| j.snapshot.id == first_id)?;
    Some(
        job.target_folder
            .clone()
            .unwrap_or_else(|| job.set.folder().to_path_buf()),
    )
}

/// Estimates extraction work cost for Shortest-Job-First batch ordering.
/// Each file incurs an approximate 512 KiB metadata/Defender overhead weight.
fn sjf_cost(job: &JobEntry) -> u64 {
    const FILE_OVERHEAD_BYTES: u64 = 512 * 1024;
    if job.snapshot.progress.bytes_total > 0 || job.snapshot.progress.files_total > 0 {
        job.snapshot.progress.bytes_total.saturating_add(
            job.snapshot
                .progress
                .files_total
                .saturating_mul(FILE_OVERHEAD_BYTES),
        )
    } else {
        job.set
            .parts()
            .map(|p| fs::metadata(p).map_or(0, |m| m.len()))
            .sum()
    }
}

fn sort_job_ids_sjf(inner: &Inner, job_ids: &mut [JobId]) {
    job_ids.sort_by_key(|&id| {
        let cost = inner
            .jobs
            .iter()
            .find(|j| j.snapshot.id == id)
            .map_or(u64::MAX, sjf_cost);
        (cost, id)
    });
}

fn build_snapshot(inner: &Inner) -> QueueSnapshot {
    let upfront_prompt = inner.upfront_gate.as_ref().map(|gate| {
        let locked_names: Vec<String> = gate
            .locked_job_ids
            .iter()
            .filter_map(|&id| {
                inner
                    .jobs
                    .iter()
                    .find(|j| j.snapshot.id == id)
                    .map(|j| j.snapshot.name.clone())
            })
            .collect();
        let timeout_remaining_secs = if gate.timeout_secs > 0 {
            let elapsed = gate.last_activity_at.elapsed().as_secs_f64();
            Some((f64::from(gate.timeout_secs) - elapsed).max(0.0).ceil() as u32)
        } else {
            None
        };
        UpfrontPasswordPrompt {
            locked_job_ids: gate.locked_job_ids.clone(),
            locked_names,
            held_unlocked_count: gate.held_unlocked_job_ids.len(),
            wrong_attempts: gate.wrong_attempts,
            timeout_remaining_secs,
            timeout_total_secs: gate.timeout_secs,
        }
    });
    QueueSnapshot {
        staged: inner.staged.iter().map(|(_, item)| item.clone()).collect(),
        jobs: inner.jobs.iter().map(|j| j.snapshot.clone()).collect(),
        upfront_prompt,
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn normalize_path_key(raw: &str) -> String {
    raw.strip_prefix(r"\\?\")
        .unwrap_or(raw)
        .replace('/', r"\")
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{AesMode, CompressionMethod, ZipWriter};

    fn make_zip(path: &Path, entries: &[(&str, &[u8])], password: Option<&str>) {
        let mut writer = ZipWriter::new(File::create(path).unwrap());
        for (name, data) in entries {
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            let options = match password {
                Some(pw) => options.with_aes_encryption(AesMode::Aes256, pw),
                None => options,
            };
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap();
    }

    struct Roomy;
    impl DiskSpace for Roomy {
        fn free(&self, _folder: &Path) -> Option<crate::room::DriveSpace> {
            None
        }
    }

    fn wait_until(predicate: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !predicate() {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for queue state"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn password_parking_lets_other_jobs_finish_then_saves_working_password() {
        let dir = tempfile::tempdir().unwrap();
        let pw_file = dir.path().join("passwords.txt");
        let locked = dir.path().join("Locked.zip");
        let plain = dir.path().join("Plain.zip");
        make_zip(&locked, &[("secret.txt", b"secret")], Some("openme"));
        make_zip(&plain, &[("hello.txt", b"world")], None);

        let queue = ExtractionQueue::new(
            PasswordStore::at(&pw_file),
            Arc::new(Roomy),
            None,
            Arc::new(|_| {}),
        );

        let res = queue.enqueue_paths(&[locked, plain], UnpackPlace::Smart, false, None);
        assert_eq!(res.job_ids.len(), 2);
        let (locked_id, plain_id) = (res.job_ids[0], res.job_ids[1]);

        // Upfront gate holds unlocked archive until user skips or unlocks.
        wait_until(|| queue.snapshot().upfront_prompt.is_some());
        assert_eq!(
            queue.snapshot().upfront_prompt.unwrap().locked_job_ids,
            vec![locked_id]
        );
        assert!(
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| j.id == plain_id && matches!(j.status, JobStatus::Queued))
        );

        // Skipping releases the unlocked job and pushes the locked one to the back as NeedsPassword.
        queue.skip_batch_passwords();
        wait_until(|| {
            let snap = queue.snapshot();
            let locked_parked = snap
                .jobs
                .iter()
                .any(|j| j.id == locked_id && matches!(j.status, JobStatus::NeedsPassword { .. }));
            let plain_done = snap
                .jobs
                .iter()
                .any(|j| j.id == plain_id && matches!(j.status, JobStatus::Done { .. }));
            locked_parked && plain_done
        });
        assert_eq!(queue.snapshot().jobs.last().map(|j| j.id), Some(locked_id));

        queue.submit_password(locked_id, "openme".to_owned(), true);
        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| j.id == locked_id && matches!(j.status, JobStatus::Done { .. }))
        });

        assert_eq!(PasswordStore::at(&pw_file).list().unwrap(), vec!["openme"]);
    }

    #[test]
    fn upfront_shared_password_unlocks_batch_and_keeps_unsaved_in_ram_only() {
        let dir = tempfile::tempdir().unwrap();
        let pw_file = dir.path().join("passwords.txt");
        let a = dir.path().join("A.zip");
        let b = dir.path().join("B.zip");
        let c = dir.path().join("C.zip");
        make_zip(&a, &[("a.txt", b"1")], Some("session-only"));
        make_zip(&b, &[("b.txt", b"2")], Some("session-only"));
        make_zip(&c, &[("c.txt", b"3")], Some("session-only"));

        let session_pws = Arc::new(SessionPasswords::new());
        let queue = ExtractionQueue::new_with_session_passwords(
            PasswordStore::at(&pw_file),
            Arc::clone(&session_pws),
            Arc::new(Roomy),
            None,
            Arc::new(|_| {}),
        );

        let res = queue.enqueue_paths(&[a, b], UnpackPlace::Smart, false, None);
        wait_until(|| {
            queue
                .snapshot()
                .upfront_prompt
                .is_some_and(|p| p.locked_job_ids.len() == 2)
        });

        // Submit with save_for_future = false -> unlocks both A and B, never writes to disk!
        queue.submit_batch_password("session-only".to_owned(), false);
        wait_until(|| {
            let snap = queue.snapshot();
            res.job_ids.iter().all(|id| {
                snap.jobs
                    .iter()
                    .any(|j| j.id == *id && matches!(j.status, JobStatus::Done { .. }))
            })
        });
        assert!(!pw_file.exists());
        assert_eq!(session_pws.list(), vec!["session-only"]);

        // Subsequent archive C in the same session auto-unlocks silently using RAM-only cache.
        let c_id = queue
            .enqueue_paths(&[c], UnpackPlace::Smart, false, None)
            .job_ids[0];
        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| j.id == c_id && matches!(j.status, JobStatus::Done { .. }))
        });
        assert!(queue.snapshot().upfront_prompt.is_none());
        assert!(!pw_file.exists());
    }

    #[test]
    fn conflict_waits_and_resolves_keep_both() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("Album.zip");
        make_zip(&archive, &[("a.txt", b"new")], None);
        fs::write(dir.path().join("a.txt"), b"existing").unwrap();

        let queue = ExtractionQueue::new(
            PasswordStore::at(dir.path().join("pw.txt")),
            Arc::new(Roomy),
            None,
            Arc::new(|_| {}),
        );
        let id = queue
            .enqueue_paths(&[archive], UnpackPlace::Smart, false, None)
            .job_ids[0];

        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| j.id == id && matches!(j.status, JobStatus::NeedsConflict { .. }))
        });

        queue.resolve_conflict(
            id,
            Some(ConflictResolution {
                action: ConflictAction::KeepBoth,
                apply_to_all: false,
            }),
        );
        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| j.id == id && matches!(j.status, JobStatus::Done { .. }))
        });
        assert!(dir.path().join("a (2).txt").exists());
    }

    #[test]
    fn duplicate_split_archive_launches_merge_into_one_job() {
        let dir = tempfile::tempdir().unwrap();
        let part1 = dir.path().join("Split.part1.rar");
        let part2 = dir.path().join("Split.part2.rar");
        fs::write(&part1, b"not a real rar 1").unwrap();
        fs::write(&part2, b"not a real rar 2").unwrap();

        let queue = ExtractionQueue::new(
            PasswordStore::at(dir.path().join("pw.txt")),
            Arc::new(Roomy),
            None,
            Arc::new(|_| {}),
        );

        let first = queue.enqueue_paths(&[part1], UnpackPlace::Smart, false, None);
        let second = queue.enqueue_paths(&[part2], UnpackPlace::Smart, false, None);

        assert_eq!(first.job_ids.len(), 1);
        assert_eq!(second.job_ids, first.job_ids);
        assert_eq!(queue.snapshot().jobs.len(), 1);
    }

    #[test]
    fn enqueue_selected_extracts_subset_and_keeps_archive() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("Bundle.zip");
        make_zip(
            &archive,
            &[
                ("docs/keep.txt", b"wanted"),
                ("docs/skip.txt", b"unwanted"),
                ("other.txt", b"ignore"),
            ],
            None,
        );
        let out_dir = dir.path().join("out");
        let set = sets_among(std::slice::from_ref(&archive)).remove(0);

        let queue = ExtractionQueue::new(
            PasswordStore::at(dir.path().join("pw.txt")),
            Arc::new(Roomy),
            None,
            Arc::new(|_| {}),
        );

        let id = queue.enqueue_selected(
            set,
            SelectionSpec {
                entry_indices: vec![0],
                entry_paths: vec!["docs/keep.txt".to_owned()],
                strip_prefix: Some("docs".to_owned()),
                expected_bytes: 6,
                expected_files: 1,
                cached_inner_tar: None,
                allow_partial: false,
            },
            1,
            out_dir.clone(),
            None,
        );

        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| j.id == id && matches!(j.status, JobStatus::Done { .. }))
        });

        let snap = queue.snapshot();
        let job = snap.jobs.iter().find(|j| j.id == id).unwrap();
        assert_eq!(job.selected_count, Some(1));
        assert!(archive.exists());
        assert_eq!(fs::read(out_dir.join("keep.txt")).unwrap(), b"wanted");
        assert!(!out_dir.join("skip.txt").exists());
        assert!(!out_dir.join("other.txt").exists());
    }

    struct FixedDriveDetector(crate::drive_kind::DriveKind);
    impl DriveDetector for FixedDriveDetector {
        fn detect(&self, _folder: &Path) -> crate::drive_kind::DriveKind {
            self.0
        }
    }

    #[test]
    fn auto_concurrency_matches_drive_kind_and_manual_override() {
        use crate::drive_kind::DriveKind;
        use std::sync::atomic::AtomicUsize;

        let dir = tempfile::tempdir().unwrap();
        let queue_ssd = ExtractionQueue::new_with_drive_detector(
            PasswordStore::at(dir.path().join("pw1.txt")),
            Arc::new(SessionPasswords::new()),
            Arc::new(Roomy),
            Arc::new(FixedDriveDetector(DriveKind::Ssd)),
            None,
            Arc::new(|_| {}),
        );
        let queue_hdd = ExtractionQueue::new_with_drive_detector(
            PasswordStore::at(dir.path().join("pw2.txt")),
            Arc::new(SessionPasswords::new()),
            Arc::new(Roomy),
            Arc::new(FixedDriveDetector(DriveKind::Hdd)),
            None,
            Arc::new(|_| {}),
        );
        let queue_unknown = ExtractionQueue::new_with_drive_detector(
            PasswordStore::at(dir.path().join("pw3.txt")),
            Arc::new(SessionPasswords::new()),
            Arc::new(Roomy),
            Arc::new(FixedDriveDetector(DriveKind::Unknown)),
            None,
            Arc::new(|_| {}),
        );

        assert_eq!(queue_ssd.max_workers_for_drive(0, "D:", None), 2);
        assert_eq!(queue_hdd.max_workers_for_drive(0, "F:", None), 1);
        assert_eq!(queue_unknown.max_workers_for_drive(0, "Z:", None), 1);
        assert_eq!(queue_hdd.max_workers_for_drive(2, "F:", None), 2);
        assert_eq!(queue_ssd.max_workers_for_drive(99, "D:", None), 4);

        // Verify SSD actually runs 2 concurrent jobs on the same drive (distinct target folders
        // so `destination_lock` does not serialize their conflict callbacks).
        let sub_a = dir.path().join("sub_a");
        let sub_b = dir.path().join("sub_b");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&sub_b).unwrap();
        let a = sub_a.join("A.zip");
        let b = sub_b.join("B.zip");
        make_zip(&a, &[("a.txt", b"alpha")], None);
        make_zip(&b, &[("b.txt", b"beta")], None);
        fs::write(sub_a.join("a.txt"), b"old-a").unwrap();
        fs::write(sub_b.join("b.txt"), b"old-b").unwrap();

        let max_conflicts = Arc::new(AtomicUsize::new(0));
        let max_conflicts_cb = Arc::clone(&max_conflicts);
        let ssd_live = ExtractionQueue::new_with_drive_detector(
            PasswordStore::at(dir.path().join("pw4.txt")),
            Arc::new(SessionPasswords::new()),
            Arc::new(Roomy),
            Arc::new(FixedDriveDetector(DriveKind::Ssd)),
            None,
            Arc::new(move |ev| {
                let QueueEvent::Snapshot(snap) = ev;
                let waiting = snap
                    .jobs
                    .iter()
                    .filter(|j| matches!(j.status, JobStatus::NeedsConflict { .. }))
                    .count();
                max_conflicts_cb.fetch_max(waiting, Ordering::SeqCst);
            }),
        );
        let ids = ssd_live
            .enqueue_paths(&[a, b], UnpackPlace::Smart, false, None)
            .job_ids;
        wait_until(|| max_conflicts.load(Ordering::SeqCst) == 2);
        for id in ids {
            ssd_live.resolve_conflict(
                id,
                Some(ConflictResolution {
                    action: ConflictAction::KeepBoth,
                    apply_to_all: false,
                }),
            );
        }
        wait_until(|| {
            ssd_live
                .snapshot()
                .jobs
                .iter()
                .all(|j| matches!(j.status, JobStatus::Done { .. }))
        });

        // Verify HDD serializes to 1, then manual override to 2 wakes the second worker.
        let sub_c = dir.path().join("sub_c");
        let sub_d = dir.path().join("sub_d");
        fs::create_dir_all(&sub_c).unwrap();
        fs::create_dir_all(&sub_d).unwrap();
        let c = sub_c.join("C.zip");
        let d = sub_d.join("D.zip");
        make_zip(&c, &[("c.txt", b"gamma")], None);
        make_zip(&d, &[("d.txt", b"delta")], None);
        fs::write(sub_c.join("c.txt"), b"old-c").unwrap();
        fs::write(sub_d.join("d.txt"), b"old-d").unwrap();

        let hdd_live = ExtractionQueue::new_with_drive_detector(
            PasswordStore::at(dir.path().join("pw5.txt")),
            Arc::new(SessionPasswords::new()),
            Arc::new(Roomy),
            Arc::new(FixedDriveDetector(DriveKind::Hdd)),
            None,
            Arc::new(|_| {}),
        );
        let hdd_ids = hdd_live
            .enqueue_paths(&[c, d], UnpackPlace::Smart, false, None)
            .job_ids;
        wait_until(|| {
            hdd_live
                .snapshot()
                .jobs
                .iter()
                .filter(|j| matches!(j.status, JobStatus::NeedsConflict { .. }))
                .count()
                == 1
        });
        thread::sleep(Duration::from_millis(80));
        assert_eq!(
            hdd_live
                .snapshot()
                .jobs
                .iter()
                .filter(|j| matches!(j.status, JobStatus::NeedsConflict { .. }))
                .count(),
            1
        );
        hdd_live.set_drive_concurrency(2);
        wait_until(|| {
            hdd_live
                .snapshot()
                .jobs
                .iter()
                .filter(|j| matches!(j.status, JobStatus::NeedsConflict { .. }))
                .count()
                == 2
        });
        for id in hdd_ids {
            hdd_live.resolve_conflict(
                id,
                Some(ConflictResolution {
                    action: ConflictAction::KeepBoth,
                    apply_to_all: false,
                }),
            );
        }
        wait_until(|| {
            hdd_live
                .snapshot()
                .jobs
                .iter()
                .all(|j| matches!(j.status, JobStatus::Done { .. }))
        });
    }

    #[test]
    fn sjf_batch_ordering_starts_smaller_archive_before_larger_one() {
        use crate::drive_kind::DriveKind;

        let dir = tempfile::tempdir().unwrap();
        let big = dir.path().join("Big.zip");
        let small = dir.path().join("Small.zip");
        let big_payload = vec![0xAB_u8; 2 * 1024 * 1024];
        make_zip(&big, &[("big.bin", &big_payload)], None);
        make_zip(&small, &[("small.txt", b"tiny")], None);
        fs::write(dir.path().join("big.bin"), b"old-big").unwrap();
        fs::write(dir.path().join("small.txt"), b"old-small").unwrap();

        let queue = ExtractionQueue::new_with_drive_detector(
            PasswordStore::at(dir.path().join("pw.txt")),
            Arc::new(SessionPasswords::new()),
            Arc::new(Roomy),
            Arc::new(FixedDriveDetector(DriveKind::Hdd)),
            None,
            Arc::new(|_| {}),
        );

        let ids = queue
            .enqueue_paths(&[big, small], UnpackPlace::Smart, false, None)
            .job_ids;
        let big_id = ids[0];
        let small_id = ids[1];

        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| matches!(j.status, JobStatus::NeedsConflict { .. }))
        });
        let first_conflict_id = queue
            .snapshot()
            .jobs
            .iter()
            .find(|j| matches!(j.status, JobStatus::NeedsConflict { .. }))
            .map(|j| j.id);
        assert_eq!(first_conflict_id, Some(small_id));

        queue.resolve_conflict(
            small_id,
            Some(ConflictResolution {
                action: ConflictAction::KeepBoth,
                apply_to_all: false,
            }),
        );
        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| j.id == big_id && matches!(j.status, JobStatus::NeedsConflict { .. }))
        });
        queue.resolve_conflict(
            big_id,
            Some(ConflictResolution {
                action: ConflictAction::KeepBoth,
                apply_to_all: false,
            }),
        );
        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .all(|j| matches!(j.status, JobStatus::Done { .. }))
        });
    }

    #[test]
    fn shut_down_waits_for_active_worker_and_cleans_work_folder_and_ledger() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("Album.zip");
        make_zip(&archive, &[("a.txt", b"new-content")], None);
        fs::write(dir.path().join("a.txt"), b"existing").unwrap();

        let ledger = Arc::new(WorkLedger::open(
            dir.path().join(crate::work_ledger::LEDGER_FILENAME),
        ));
        let queue = ExtractionQueue::new(
            PasswordStore::at(dir.path().join("pw.txt")),
            Arc::new(Roomy),
            None,
            Arc::new(|_| {}),
        );
        queue.set_work_ledger(Arc::clone(&ledger));

        let id = queue
            .enqueue_paths(&[archive], UnpackPlace::Smart, false, None)
            .job_ids[0];
        wait_until(|| {
            queue
                .snapshot()
                .jobs
                .iter()
                .any(|j| j.id == id && matches!(j.status, JobStatus::NeedsConflict { .. }))
        });

        let active_entries = ledger.entries();
        assert_eq!(active_entries.len(), 1);
        assert!(active_entries[0].path.exists());

        assert!(queue.shut_down_with_timeout(Duration::from_secs(5)));
        assert!(ledger.entries().is_empty());
        assert!(!active_entries[0].path.exists());
    }
}
