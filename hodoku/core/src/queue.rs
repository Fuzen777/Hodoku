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
use crate::passwords::PasswordStore;
use crate::pause::PauseToken;
use crate::room::{self, DiskSpace, SystemDisks};
use crate::unpack::{
    self, ArchiveSet, Conflict, ConflictAction, ConflictResolution, Progress, Request,
    SelectiveRequest, UnpackError, UnpackPlace, UnpackProblem, is_supported_archive_path,
    recycle_archive_if_complete, sets_among, temp_work_folder_in,
};
use crate::window_delay::estimate_remaining_secs;

/// Minimum interval between emitted progress events during active extraction (~15 Hz).
const PROGRESS_THROTTLE: Duration = Duration::from_millis(65);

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshot {
    pub staged: Vec<StagedArchive>,
    pub jobs: Vec<JobSnapshot>,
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
}

struct RunJobArgs {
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

struct Inner {
    staged: Vec<(ArchiveSet, StagedArchive)>,
    jobs: Vec<JobEntry>,
    drive_queues: HashMap<String, VecDeque<JobId>>,
    active_drives: HashSet<String>,
    shutting_down: bool,
}

pub struct ExtractionQueue {
    inner: Mutex<Inner>,
    next_id: AtomicU64,
    passwords: PasswordStore,
    disks: Arc<dyn DiskSpace>,
    seven_zip_path: Option<PathBuf>,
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
        Arc::new(Self {
            inner: Mutex::new(Inner {
                staged: Vec::new(),
                jobs: Vec::new(),
                drive_queues: HashMap::new(),
                active_drives: HashSet::new(),
                shutting_down: false,
            }),
            next_id: AtomicU64::new(1),
            passwords,
            disks,
            seven_zip_path,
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
        self.enqueue_sets(staged_sets, place, delete_after, target_folder)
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
        let job_ids = self.enqueue_sets(sets, place, delete_after, target_folder);
        EnqueueResult {
            job_ids,
            unsupported,
        }
    }

    fn enqueue_sets(
        self: &Arc<Self>,
        sets: Vec<ArchiveSet>,
        place: UnpackPlace,
        delete_after: bool,
        target_folder: Option<PathBuf>,
    ) -> Vec<JobId> {
        let mut job_ids = Vec::new();
        let mut drives_to_spawn = Vec::new();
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
                let snapshot = JobSnapshot {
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
                    set,
                    drive: drive.clone(),
                    place,
                    delete_after,
                    target_folder: target_folder.clone(),
                    snapshot,
                    cancel: CancelToken::new(),
                    pause: PauseToken::new(),
                    pending_password: None,
                    session_password: None,
                    wrong_attempts: 0,
                    remembered_conflict: None,
                    conflict_waiter: None,
                    selection: None,
                });
                inner
                    .drive_queues
                    .entry(drive.clone())
                    .or_default()
                    .push_back(id);
                if inner.active_drives.insert(drive.clone()) {
                    drives_to_spawn.push(drive);
                }
                job_ids.push(id);
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
        for drive in drives_to_spawn {
            self.spawn_drive_worker(drive);
        }
        job_ids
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
            if inner.active_drives.insert(drive.clone()) {
                drive_to_spawn = Some(drive);
            }
            (id, build_snapshot(&inner))
        };
        self.emit_snapshot(snapshot);
        if let Some(drive) = drive_to_spawn {
            self.spawn_drive_worker(drive);
        }
        job_id
    }

    pub fn submit_password(
        self: &Arc<Self>,
        job_id: JobId,
        password: String,
        save_for_future: bool,
    ) {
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
            if inner.active_drives.insert(drive.clone()) {
                drive_to_spawn = Some(drive);
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
        if let Some(drive) = drive_to_spawn {
            self.spawn_drive_worker(drive);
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
            if inner.active_drives.insert(drive.clone()) {
                drive_to_spawn = Some(drive);
            }
            build_snapshot(&inner)
        };
        self.emit_snapshot(snapshot);
        if let Some(drive) = drive_to_spawn {
            self.spawn_drive_worker(drive);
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
    }

    fn emit_snapshot(&self, snapshot: QueueSnapshot) {
        (self.on_event)(QueueEvent::Snapshot(snapshot));
    }

    fn spawn_drive_worker(self: &Arc<Self>, drive: String) {
        let queue = Arc::clone(self);
        thread::spawn(move || {
            loop {
                if queue.shut_down_flag.load(Ordering::SeqCst) {
                    let mut inner = queue
                        .inner
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    inner.active_drives.remove(&drive);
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
                        inner.active_drives.remove(&drive);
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
            if let Ok(saved) = self.passwords.list() {
                for pw in saved {
                    if !candidates.contains(&pw) {
                        candidates.push(pw);
                    }
                }
            }
        }

        let target = target_folder.unwrap_or_else(|| set.folder());
        let work_folder = temp_work_folder_in(target);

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

        let outcome = if let Some(sel) = &selection {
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
                                None => true,
                            };
                            if should_save {
                                let _ = self.passwords.record_used(used_pw);
                            }
                        }
                        let deleted = if delete_after {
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
                            files: unpacked.files.len(),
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

fn build_snapshot(inner: &Inner) -> QueueSnapshot {
    QueueSnapshot {
        staged: inner.staged.iter().map(|(_, item)| item.clone()).collect(),
        jobs: inner.jobs.iter().map(|j| j.snapshot.clone()).collect(),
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
}
