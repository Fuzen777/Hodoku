//! Maps extraction queue snapshots to Windows taskbar progress bar states.

use crate::queue::{JobStatus, QueueSnapshot};

/// Taskbar button progress state aggregated across non-cancelled jobs in the queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarProgress {
    /// No progress bar shown (idle, finished cleanly, or cancelled only).
    Hidden,
    /// Work is queued or extracting before total byte size is known.
    Indeterminate,
    /// Green bar at `0..=100` while at least one job is queued or actively extracting.
    Normal(u64),
    /// Yellow bar at `0..=100` when all remaining unfinished jobs are paused or waiting for input.
    Paused(u64),
    /// Red bar at `0..=100` when at least one non-cancelled job has failed.
    Error(u64),
}

impl TaskbarProgress {
    /// Returns `true` when both values belong to the same visual state kind (ignoring percent).
    pub fn same_kind(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Hidden, Self::Hidden)
                | (Self::Indeterminate, Self::Indeterminate)
                | (Self::Normal(_), Self::Normal(_))
                | (Self::Paused(_), Self::Paused(_))
                | (Self::Error(_), Self::Error(_))
        )
    }
}

/// Computes the aggregate taskbar progress indicator for `snapshot`.
pub fn compute(snapshot: &QueueSnapshot) -> TaskbarProgress {
    let mut bytes_done = 0_u64;
    let mut bytes_total = 0_u64;
    let mut has_failed = false;
    let mut has_running = false;
    let mut has_waiting = false;

    for job in &snapshot.jobs {
        if matches!(job.status, JobStatus::Cancelled) {
            continue;
        }
        match &job.status {
            JobStatus::Done { bytes, .. } => {
                if job.progress.bytes_total > 0 {
                    bytes_done = bytes_done.saturating_add(job.progress.bytes_total);
                    bytes_total = bytes_total.saturating_add(job.progress.bytes_total);
                } else if *bytes > 0 {
                    bytes_done = bytes_done.saturating_add(*bytes);
                    bytes_total = bytes_total.saturating_add(*bytes);
                }
            }
            JobStatus::Failed { .. } => {
                has_failed = true;
                bytes_done = bytes_done
                    .saturating_add(job.progress.bytes_done.min(job.progress.bytes_total));
                bytes_total = bytes_total.saturating_add(job.progress.bytes_total);
            }
            JobStatus::Queued | JobStatus::Extracting => {
                has_running = true;
                bytes_done = bytes_done
                    .saturating_add(job.progress.bytes_done.min(job.progress.bytes_total));
                bytes_total = bytes_total.saturating_add(job.progress.bytes_total);
            }
            JobStatus::Paused
            | JobStatus::NeedsPassword { .. }
            | JobStatus::NeedsConflict { .. } => {
                has_waiting = true;
                bytes_done = bytes_done
                    .saturating_add(job.progress.bytes_done.min(job.progress.bytes_total));
                bytes_total = bytes_total.saturating_add(job.progress.bytes_total);
            }
            JobStatus::Cancelled => {}
        }
    }

    let pct = percent(bytes_done, bytes_total);
    if has_failed {
        return TaskbarProgress::Error(pct.unwrap_or(100));
    }
    if snapshot.upfront_prompt.is_some() {
        return TaskbarProgress::Paused(pct.unwrap_or(0));
    }
    if has_running {
        return pct.map_or(TaskbarProgress::Indeterminate, TaskbarProgress::Normal);
    }
    if has_waiting {
        return TaskbarProgress::Paused(pct.unwrap_or(100));
    }
    TaskbarProgress::Hidden
}

fn percent(done: u64, total: u64) -> Option<u64> {
    if total == 0 {
        return None;
    }
    let clamped = done.min(total);
    Some(((u128::from(clamped) * 100) / u128::from(total)) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{ConflictInfo, JobSnapshot};
    use crate::unpack::{Progress, UnpackPlace, UnpackProblem};

    fn job(id: u64, status: JobStatus, bytes_done: u64, bytes_total: u64) -> JobSnapshot {
        JobSnapshot {
            test_only: false,
            id,
            name: format!("Archive{id}.zip"),
            archive_path: format!(r"D:\Archive{id}.zip"),
            parts_count: 1,
            format: "ZIP".to_owned(),
            drive: "D:".to_owned(),
            place: UnpackPlace::Smart,
            delete_after: false,
            target_folder: None,
            status,
            progress: Progress {
                bytes_done,
                bytes_total,
                files_done: 0,
                files_total: 0,
            },
            bytes_per_sec: 0.0,
            eta_seconds: None,
            created_ms: 0,
            selected_count: None,
        }
    }

    fn snap(jobs: Vec<JobSnapshot>) -> QueueSnapshot {
        QueueSnapshot {
            staged: Vec::new(),
            jobs,
            upfront_prompt: None,
        }
    }

    #[test]
    fn empty_done_and_cancelled_queues_are_hidden() {
        assert_eq!(compute(&snap(vec![])), TaskbarProgress::Hidden);
        assert_eq!(
            compute(&snap(vec![job(1, JobStatus::Cancelled, 50, 100)])),
            TaskbarProgress::Hidden
        );
        assert_eq!(
            compute(&snap(vec![job(
                1,
                JobStatus::Done {
                    placed: r"D:\Archive1".to_owned(),
                    files: 2,
                    bytes: 100,
                    skipped: Vec::new(),
                    deleted: false,
                    password_used: false,
                },
                100,
                100
            )])),
            TaskbarProgress::Hidden
        );
    }

    #[test]
    fn extracting_reports_indeterminate_or_aggregate_percent() {
        assert_eq!(
            compute(&snap(vec![job(1, JobStatus::Queued, 0, 0)])),
            TaskbarProgress::Indeterminate
        );
        assert_eq!(
            compute(&snap(vec![
                job(
                    1,
                    JobStatus::Done {
                        placed: r"D:\A".to_owned(),
                        files: 1,
                        bytes: 100,
                        skipped: Vec::new(),
                        deleted: false,
                        password_used: false,
                    },
                    100,
                    100
                ),
                job(2, JobStatus::Extracting, 50, 100),
            ])),
            TaskbarProgress::Normal(75)
        );
    }

    #[test]
    fn paused_and_attention_prompts_show_paused_yellow() {
        assert_eq!(
            compute(&snap(vec![job(1, JobStatus::Paused, 40, 100)])),
            TaskbarProgress::Paused(40)
        );
        assert_eq!(
            compute(&snap(vec![job(
                1,
                JobStatus::NeedsPassword { wrong_attempts: 0 },
                0,
                200
            )])),
            TaskbarProgress::Paused(0)
        );
        assert_eq!(
            compute(&snap(vec![job(
                1,
                JobStatus::NeedsConflict {
                    conflict: ConflictInfo {
                        differing_files: 0,
                        existing_path: r"D:\A".to_owned(),
                        name: "A".to_owned(),
                        incoming_is_dir: false,
                        existing_is_dir: false,
                    }
                },
                60,
                100
            )])),
            TaskbarProgress::Paused(60)
        );
        // Active running job keeps bar Normal rather than Paused while another waits.
        assert_eq!(
            compute(&snap(vec![
                job(1, JobStatus::NeedsPassword { wrong_attempts: 0 }, 0, 100),
                job(2, JobStatus::Extracting, 50, 100),
            ])),
            TaskbarProgress::Normal(25)
        );
    }

    #[test]
    fn failed_job_shows_error_state() {
        assert_eq!(
            compute(&snap(vec![
                job(
                    1,
                    JobStatus::Failed {
                        problem: UnpackProblem::Damaged {
                            detail: "bad zip".to_owned()
                        },
                        message: "bad zip".to_owned()
                    },
                    20,
                    100
                ),
                job(2, JobStatus::Extracting, 80, 100),
            ])),
            TaskbarProgress::Error(50)
        );
        assert_eq!(
            compute(&snap(vec![job(
                1,
                JobStatus::Failed {
                    problem: UnpackProblem::Damaged {
                        detail: "bad zip".to_owned()
                    },
                    message: "bad zip".to_owned()
                },
                0,
                0
            )])),
            TaskbarProgress::Error(100)
        );
    }
}
