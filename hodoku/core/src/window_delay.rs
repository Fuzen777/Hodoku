//! Pure window visibility and auto-close policy for quick-job suppression (`HODO-003`).
//!
//! Rules:
//! - Manual launch or double-clicked staged archives always show immediately and never auto-close.
//! - Direct `--extract` jobs start hidden:
//!   - Show immediately for a password prompt, name conflict, error, or skipped item.
//!   - Otherwise if `show_after_secs <= 0`, show immediately.
//!   - If `0 < show_after_secs < 1`, show once `elapsed >= show_after_secs`.
//!   - If `show_after_secs >= 1`, estimate remaining time after 1 s using both byte rate and file
//!     rate (`max(eta_bytes, eta_files)`); show now if `elapsed + eta > show_after_secs`, and show
//!     at `show_after_secs` unless the queue is about to finish (`eta <= 0.3 s` and >= 95% done).
//!   - Once shown, stay visible for at least 1 s before auto-closing on clean completion.

use std::time::{Duration, Instant};

/// Time after launch before estimating remaining duration from throughput.
pub const ESTIMATE_AFTER_SECS: f64 = 1.0;
/// Minimum time the window stays visible once shown before auto-closing on clean completion.
pub const MIN_VISIBLE_AFTER_SHOW_SECS: f64 = 1.0;
/// Remaining-time threshold considered "almost done" when `elapsed >= show_after_secs`.
pub const ALMOST_DONE_REMAINING_SECS: f64 = 0.3;
/// Grace period after the last cold `AutoExtract` enqueue before auto-closing a hidden window,
/// giving concurrent multi-archive shell launches time to forward their arguments.
pub const COLD_BURST_GRACE_SECS: f64 = 0.6;

/// How the current Hodoku session was started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    /// Opened directly with no archive arguments.
    Manual,
    /// Double-clicked archive(s) staged for user review before extracting.
    Staged,
    /// Started with `--extract` (e.g. from the right-click menu or script).
    AutoExtract,
}

/// Snapshot of aggregate queue state fed to `WindowVisibilityPolicy`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibilityInput {
    pub now: Instant,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: u64,
    pub files_total: u64,
    /// True when any job requires password input, conflict resolution, failed, or skipped items.
    pub needs_attention: bool,
    pub all_finished: bool,
    pub all_succeeded_without_skips: bool,
    /// True once the user interacted with the window (e.g. dropped another archive or opened Settings).
    pub user_interacted: bool,
}

/// Action recommended by `WindowVisibilityPolicy::evaluate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisibilityAction {
    StayHidden,
    Show,
    StayVisible,
    AutoClose,
}

/// Tracks launch mode, delay setting, and when the window first became visible.
#[derive(Debug, Clone)]
pub struct WindowVisibilityPolicy {
    launch_mode: LaunchMode,
    show_after_secs: f64,
    started_at: Instant,
    last_enqueue_at: Instant,
    shown_at: Option<Instant>,
}

impl WindowVisibilityPolicy {
    pub fn new(launch_mode: LaunchMode, show_after_secs: f64, started_at: Instant) -> Self {
        Self {
            launch_mode,
            show_after_secs: if show_after_secs.is_finite() {
                show_after_secs.max(0.0)
            } else {
                3.0
            },
            started_at,
            last_enqueue_at: started_at,
            shown_at: None,
        }
    }

    /// Records a new archive arrival so hidden cold launches wait for sibling shell invocations.
    pub fn note_enqueue(&mut self, now: Instant) {
        self.last_enqueue_at = now;
    }

    pub fn launch_mode(&self) -> LaunchMode {
        self.launch_mode
    }

    pub fn set_show_after_secs(&mut self, secs: f64) {
        if secs.is_finite() {
            self.show_after_secs = secs.max(0.0);
        }
    }

    /// Switches to manual/staged mode (never auto-close) when the user opens Hodoku directly or
    /// stages archives while an auto-extract job is running.
    pub fn pin_visible(&mut self) {
        if self.launch_mode == LaunchMode::AutoExtract {
            self.launch_mode = LaunchMode::Manual;
        }
    }

    pub fn mark_shown(&mut self, now: Instant) {
        if self.shown_at.is_none() {
            self.shown_at = Some(now);
        }
    }

    pub fn is_shown(&self) -> bool {
        self.shown_at.is_some()
    }

    pub fn evaluate(&self, input: &VisibilityInput) -> VisibilityAction {
        let elapsed = input
            .now
            .saturating_duration_since(self.started_at)
            .as_secs_f64();

        if self.launch_mode != LaunchMode::AutoExtract || input.user_interacted {
            return if self.shown_at.is_some() {
                VisibilityAction::StayVisible
            } else {
                VisibilityAction::Show
            };
        }

        if input.needs_attention {
            return if self.shown_at.is_some() {
                VisibilityAction::StayVisible
            } else {
                VisibilityAction::Show
            };
        }

        if input.all_finished && input.all_succeeded_without_skips {
            return match self.shown_at {
                None => {
                    let since_enqueue = input
                        .now
                        .saturating_duration_since(self.last_enqueue_at)
                        .as_secs_f64();
                    if since_enqueue >= COLD_BURST_GRACE_SECS {
                        VisibilityAction::AutoClose
                    } else {
                        VisibilityAction::StayHidden
                    }
                }
                Some(shown_at) => {
                    let visible_for = input.now.saturating_duration_since(shown_at).as_secs_f64();
                    if visible_for >= MIN_VISIBLE_AFTER_SHOW_SECS {
                        VisibilityAction::AutoClose
                    } else {
                        VisibilityAction::StayVisible
                    }
                }
            };
        }

        if self.shown_at.is_some() {
            return VisibilityAction::StayVisible;
        }

        if self.show_after_secs <= 0.0 {
            return VisibilityAction::Show;
        }

        if self.show_after_secs < ESTIMATE_AFTER_SECS {
            return if elapsed >= self.show_after_secs {
                VisibilityAction::Show
            } else {
                VisibilityAction::StayHidden
            };
        }

        let eta = estimate_remaining_secs(
            elapsed,
            input.bytes_done,
            input.bytes_total,
            input.files_done,
            input.files_total,
        );
        let progress = combined_progress(
            input.bytes_done,
            input.bytes_total,
            input.files_done,
            input.files_total,
        );

        let almost_done = eta.is_some_and(|remaining| remaining <= ALMOST_DONE_REMAINING_SECS)
            && progress >= 0.95;

        if elapsed >= self.show_after_secs {
            if almost_done {
                return VisibilityAction::StayHidden;
            }
            return VisibilityAction::Show;
        }

        if elapsed >= ESTIMATE_AFTER_SECS
            && let Some(remaining) = eta
            && elapsed + remaining > self.show_after_secs
            && !almost_done
        {
            return VisibilityAction::Show;
        }

        VisibilityAction::StayHidden
    }
}

/// Estimates remaining seconds using the slower of byte throughput and file throughput so many
/// tiny files never fool the estimator.
pub fn estimate_remaining_secs(
    elapsed_secs: f64,
    bytes_done: u64,
    bytes_total: u64,
    files_done: u64,
    files_total: u64,
) -> Option<f64> {
    if elapsed_secs <= 0.0 {
        return None;
    }
    let eta_bytes = if bytes_total > 0 && bytes_done > 0 {
        let rate = bytes_done as f64 / elapsed_secs;
        let left = bytes_total.saturating_sub(bytes_done) as f64;
        Some(left / rate)
    } else {
        None
    };
    let eta_files = if files_total > 0 && files_done > 0 {
        let rate = files_done as f64 / elapsed_secs;
        let left = files_total.saturating_sub(files_done) as f64;
        Some(left / rate)
    } else {
        None
    };
    match (eta_bytes, eta_files) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn combined_progress(bytes_done: u64, bytes_total: u64, files_done: u64, files_total: u64) -> f64 {
    let byte_ratio = if bytes_total > 0 {
        Some((bytes_done as f64 / bytes_total as f64).clamp(0.0, 1.0))
    } else {
        None
    };
    let file_ratio = if files_total > 0 {
        Some((files_done as f64 / files_total as f64).clamp(0.0, 1.0))
    } else {
        None
    };
    match (byte_ratio, file_ratio) {
        (Some(b), Some(f)) => b.min(f),
        (Some(b), None) => b,
        (None, Some(f)) => f,
        (None, None) => 0.0,
    }
}

/// Convenience helper for building an `Instant` offset in tests.
pub fn elapsed_duration(secs: f64) -> Duration {
    Duration::from_secs_f64(secs.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(t0: Instant, elapsed: f64, bytes: (u64, u64), files: (u64, u64)) -> VisibilityInput {
        VisibilityInput {
            now: t0 + elapsed_duration(elapsed),
            bytes_done: bytes.0,
            bytes_total: bytes.1,
            files_done: files.0,
            files_total: files.1,
            needs_attention: false,
            all_finished: false,
            all_succeeded_without_skips: false,
            user_interacted: false,
        }
    }

    #[test]
    fn manual_and_staged_always_show_and_never_auto_close() {
        let t0 = Instant::now();
        for mode in [LaunchMode::Manual, LaunchMode::Staged] {
            let mut policy = WindowVisibilityPolicy::new(mode, 3.0, t0);
            let mut inp = input(t0, 0.0, (0, 100), (0, 1));
            assert_eq!(policy.evaluate(&inp), VisibilityAction::Show);
            policy.mark_shown(t0);
            inp.all_finished = true;
            inp.all_succeeded_without_skips = true;
            inp.now = t0 + elapsed_duration(10.0);
            assert_eq!(policy.evaluate(&inp), VisibilityAction::StayVisible);
        }
    }

    #[test]
    fn quick_job_finishes_hidden_without_showing() {
        let t0 = Instant::now();
        let policy = WindowVisibilityPolicy::new(LaunchMode::AutoExtract, 3.0, t0);

        // At 1.0 s: 60% done -> eta ~0.67 s -> total ~1.67 s <= 3 s -> stay hidden.
        assert_eq!(
            policy.evaluate(&input(t0, 1.0, (600, 1000), (6, 10))),
            VisibilityAction::StayHidden
        );

        // Finishes at 1.8 s cleanly -> auto-close silently.
        let mut done = input(t0, 1.8, (1000, 1000), (10, 10));
        done.all_finished = true;
        done.all_succeeded_without_skips = true;
        assert_eq!(policy.evaluate(&done), VisibilityAction::AutoClose);
    }

    #[test]
    fn slow_bytes_or_many_small_files_show_after_one_second() {
        let t0 = Instant::now();
        let policy = WindowVisibilityPolicy::new(LaunchMode::AutoExtract, 3.0, t0);

        // Slow bytes.
        assert_eq!(
            policy.evaluate(&input(t0, 1.0, (100, 1000), (1, 2))),
            VisibilityAction::Show
        );

        // Fast bytes, slow file count (many tiny files).
        assert_eq!(
            policy.evaluate(&input(t0, 1.0, (900, 1000), (50, 5000))),
            VisibilityAction::Show
        );
    }

    #[test]
    fn delay_zero_and_sub_second_behave_as_specified() {
        let t0 = Instant::now();
        let zero = WindowVisibilityPolicy::new(LaunchMode::AutoExtract, 0.0, t0);
        assert_eq!(
            zero.evaluate(&input(t0, 0.0, (0, 100), (0, 1))),
            VisibilityAction::Show
        );

        let half = WindowVisibilityPolicy::new(LaunchMode::AutoExtract, 0.5, t0);
        assert_eq!(
            half.evaluate(&input(t0, 0.3, (1, 100), (0, 1))),
            VisibilityAction::StayHidden
        );
        assert_eq!(
            half.evaluate(&input(t0, 0.5, (1, 100), (0, 1))),
            VisibilityAction::Show
        );
    }

    #[test]
    fn almost_done_at_deadline_stays_hidden() {
        let t0 = Instant::now();
        let policy = WindowVisibilityPolicy::new(LaunchMode::AutoExtract, 3.0, t0);
        assert_eq!(
            policy.evaluate(&input(t0, 3.0, (980, 1000), (98, 100))),
            VisibilityAction::StayHidden
        );
        // But if progress is lower at 3 s, show anyway.
        assert_eq!(
            policy.evaluate(&input(t0, 3.0, (500, 1000), (50, 100))),
            VisibilityAction::Show
        );
    }

    #[test]
    fn attention_shows_immediately_and_min_visible_hold_applies() {
        let t0 = Instant::now();
        let mut policy = WindowVisibilityPolicy::new(LaunchMode::AutoExtract, 3.0, t0);

        let mut attn = input(t0, 0.1, (10, 1000), (0, 5));
        attn.needs_attention = true;
        assert_eq!(policy.evaluate(&attn), VisibilityAction::Show);

        policy.mark_shown(t0 + elapsed_duration(1.0));
        let mut done = input(t0, 1.4, (1000, 1000), (5, 5));
        done.all_finished = true;
        done.all_succeeded_without_skips = true;
        // Only visible for 0.4 s -> hold.
        assert_eq!(policy.evaluate(&done), VisibilityAction::StayVisible);

        done.now = t0 + elapsed_duration(2.1);
        // Visible for 1.1 s -> auto-close.
        assert_eq!(policy.evaluate(&done), VisibilityAction::AutoClose);
    }

    #[test]
    fn cold_burst_grace_waits_for_late_sibling_launches() {
        let t0 = Instant::now();
        let mut policy = WindowVisibilityPolicy::new(LaunchMode::AutoExtract, 3.0, t0);

        let mut done = input(t0, 0.15, (100, 100), (1, 1));
        done.all_finished = true;
        done.all_succeeded_without_skips = true;
        assert_eq!(policy.evaluate(&done), VisibilityAction::StayHidden);

        // Second archive arrives at 0.4 s, pushing grace window forward to 1.0 s.
        policy.note_enqueue(t0 + elapsed_duration(0.4));
        done.now = t0 + elapsed_duration(0.8);
        assert_eq!(policy.evaluate(&done), VisibilityAction::StayHidden);

        done.now = t0 + elapsed_duration(1.05);
        assert_eq!(policy.evaluate(&done), VisibilityAction::AutoClose);
    }
}
