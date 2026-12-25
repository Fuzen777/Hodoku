import type { JobSnapshot } from "./types";

export type QueueGroupId = "attention" | "extracting" | "waiting" | "finished";

export interface QueueGroup {
  id: QueueGroupId;
  jobs: JobSnapshot[];
}

const GROUP_ORDER: QueueGroupId[] = ["attention", "extracting", "waiting", "finished"];

export function queueGroupOf(job: JobSnapshot): QueueGroupId {
  switch (job.status.kind) {
    case "needsPassword":
    case "needsConflict":
    case "failed":
      return "attention";
    case "done":
      return job.status.skipped.length > 0 ? "attention" : "finished";
    case "extracting":
    case "paused":
      return "extracting";
    case "queued":
      return "waiting";
    case "cancelled":
      return "finished";
  }
}

export function groupQueueJobs(jobs: JobSnapshot[]): QueueGroup[] {
  const buckets: Record<QueueGroupId, JobSnapshot[]> = {
    attention: [],
    extracting: [],
    waiting: [],
    finished: [],
  };
  for (const job of jobs) {
    buckets[queueGroupOf(job)].push(job);
  }
  return GROUP_ORDER.filter((id) => buckets[id].length > 0).map((id) => ({
    id,
    jobs: buckets[id],
  }));
}

export function shouldShowGroupHeaders(groups: QueueGroup[]): boolean {
  return groups.length >= 2;
}

export function defaultCollapsedGroups(groups: QueueGroup[]): Record<QueueGroupId, boolean> {
  const hasActiveOrWaiting = groups.some((group) => group.id !== "finished");
  return {
    attention: false,
    extracting: false,
    waiting: false,
    finished: hasActiveOrWaiting,
  };
}
