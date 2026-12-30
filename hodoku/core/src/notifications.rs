//! Pure state-transition tracker emitting one-shot notifications and attention events from
//! extraction queue snapshots (never repeating across progress ticks).

use std::collections::{HashMap, HashSet};

use crate::queue::{JobId, JobStatus, QueueSnapshot};

/// One-shot job event surfaced to the desktop shell for foregrounding, taskbar flashing, or toasts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEvent {
    BatchPasswordRequired {
        locked_count: usize,
        wrong_attempts: u32,
    },
    PasswordRequired {
        job_id: JobId,
        archive_name: String,
        wrong_attempts: u32,
    },
    ConflictDetected {
        job_id: JobId,
        archive_name: String,
        conflict_name: String,
    },
    ExtractionFailed {
        job_id: JobId,
        archive_name: String,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum SeenState {
    Other,
    NeedsPassword { wrong_attempts: u32 },
    NeedsConflict { existing_path: String },
    Failed { message: String },
}

/// Tracks seen per-job statuses and emits transitions only when attention or failure states change.
#[derive(Debug, Default)]
pub struct NotificationTracker {
    seen: HashMap<JobId, SeenState>,
    seen_upfront: Option<(usize, u32)>,
}

impl NotificationTracker {
    pub fn observe(&mut self, snapshot: &QueueSnapshot) -> Vec<JobEvent> {
        let mut events = Vec::new();
        let next_upfront = snapshot
            .upfront_prompt
            .as_ref()
            .map(|prompt| (prompt.locked_job_ids.len(), prompt.wrong_attempts));
        if next_upfront != self.seen_upfront {
            self.seen_upfront = next_upfront;
            if let Some((locked_count, wrong_attempts)) = next_upfront {
                events.push(JobEvent::BatchPasswordRequired {
                    locked_count,
                    wrong_attempts,
                });
            }
        }
        let mut live_ids = HashSet::with_capacity(snapshot.jobs.len());

        for job in &snapshot.jobs {
            live_ids.insert(job.id);
            let next_state = match &job.status {
                JobStatus::NeedsPassword { wrong_attempts } => SeenState::NeedsPassword {
                    wrong_attempts: *wrong_attempts,
                },
                JobStatus::NeedsConflict { conflict } => SeenState::NeedsConflict {
                    existing_path: conflict.existing_path.clone(),
                },
                JobStatus::Failed { message, .. } => SeenState::Failed {
                    message: message.clone(),
                },
                _ => SeenState::Other,
            };

            let prev = self.seen.insert(job.id, next_state.clone());
            if prev.as_ref() == Some(&next_state) {
                continue;
            }

            match next_state {
                SeenState::NeedsPassword { wrong_attempts } => {
                    events.push(JobEvent::PasswordRequired {
                        job_id: job.id,
                        archive_name: job.name.clone(),
                        wrong_attempts,
                    });
                }
                SeenState::NeedsConflict { .. } => {
                    if let JobStatus::NeedsConflict { conflict } = &job.status {
                        events.push(JobEvent::ConflictDetected {
                            job_id: job.id,
                            archive_name: job.name.clone(),
                            conflict_name: conflict.name.clone(),
                        });
                    }
                }
                SeenState::Failed { message } => {
                    events.push(JobEvent::ExtractionFailed {
                        job_id: job.id,
                        archive_name: job.name.clone(),
                        message,
                    });
                }
                SeenState::Other => {}
            }
        }

        self.seen.retain(|id, _| live_ids.contains(id));
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue::{ConflictInfo, JobSnapshot};
    use crate::unpack::{Progress, UnpackPlace, UnpackProblem};

    fn job(id: u64, status: JobStatus) -> JobSnapshot {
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
            progress: Progress::default(),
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
    fn emits_once_per_transition_and_re_emits_on_new_attempt_or_conflict() {
        let mut tracker = NotificationTracker::default();

        // Password prompt fires once, ignores repeated snapshot, re-fires on wrong attempt increment.
        let pw0 = snap(vec![job(1, JobStatus::NeedsPassword { wrong_attempts: 0 })]);
        assert_eq!(
            tracker.observe(&pw0),
            vec![JobEvent::PasswordRequired {
                job_id: 1,
                archive_name: "Archive1.zip".to_owned(),
                wrong_attempts: 0,
            }]
        );
        assert!(tracker.observe(&pw0).is_empty());

        let pw1 = snap(vec![job(1, JobStatus::NeedsPassword { wrong_attempts: 1 })]);
        assert_eq!(
            tracker.observe(&pw1),
            vec![JobEvent::PasswordRequired {
                job_id: 1,
                archive_name: "Archive1.zip".to_owned(),
                wrong_attempts: 1,
            }]
        );

        // Conflict re-fires when existing_path changes.
        let c1 = snap(vec![job(
            2,
            JobStatus::NeedsConflict {
                conflict: ConflictInfo {
                    differing_files: 0,
                    existing_path: r"D:\a.txt".to_owned(),
                    name: "a.txt".to_owned(),
                    incoming_is_dir: false,
                    existing_is_dir: false,
                },
            },
        )]);
        assert_eq!(
            tracker.observe(&c1),
            vec![JobEvent::ConflictDetected {
                job_id: 2,
                archive_name: "Archive2.zip".to_owned(),
                conflict_name: "a.txt".to_owned(),
            }]
        );
        assert!(tracker.observe(&c1).is_empty());

        let c2 = snap(vec![job(
            2,
            JobStatus::NeedsConflict {
                conflict: ConflictInfo {
                    differing_files: 0,
                    existing_path: r"D:\b.txt".to_owned(),
                    name: "b.txt".to_owned(),
                    incoming_is_dir: false,
                    existing_is_dir: false,
                },
            },
        )]);
        assert_eq!(
            tracker.observe(&c2),
            vec![JobEvent::ConflictDetected {
                job_id: 2,
                archive_name: "Archive2.zip".to_owned(),
                conflict_name: "b.txt".to_owned(),
            }]
        );

        // Failure emits once and re-emits after retry -> fail.
        let fail = snap(vec![job(
            3,
            JobStatus::Failed {
                problem: UnpackProblem::Damaged {
                    detail: "crc".to_owned(),
                },
                message: "Archive is damaged.".to_owned(),
            },
        )]);
        assert_eq!(
            tracker.observe(&fail),
            vec![JobEvent::ExtractionFailed {
                job_id: 3,
                archive_name: "Archive3.zip".to_owned(),
                message: "Archive is damaged.".to_owned(),
            }]
        );
        assert!(tracker.observe(&fail).is_empty());

        // Clearing job 3 removes it from tracker; a retry returning to Extracting resets it.
        assert!(
            tracker
                .observe(&snap(vec![job(3, JobStatus::Extracting)]))
                .is_empty()
        );
        assert_eq!(
            tracker.observe(&fail),
            vec![JobEvent::ExtractionFailed {
                job_id: 3,
                archive_name: "Archive3.zip".to_owned(),
                message: "Archive is damaged.".to_owned(),
            }]
        );
    }
}
