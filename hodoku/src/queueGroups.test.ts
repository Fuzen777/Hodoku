import { describe, expect, it } from "vitest";
import {
  defaultCollapsedGroups,
  groupQueueJobs,
  shouldShowGroupHeaders,
} from "./queueGroups";
import type { JobSnapshot, JobStatus } from "./types";

function makeJob(id: number, status: JobStatus): JobSnapshot {
  return {
    id,
    name: `Archive${id}.zip`,
    archivePath: `D:\\Archive${id}.zip`,
    partsCount: 1,
    format: "ZIP",
    drive: "D:",
    place: "smart",
    deleteAfter: false,
    targetFolder: null,
    status,
    progress: { bytesDone: 0, bytesTotal: 100, filesDone: 0, filesTotal: 1 },
    bytesPerSec: 0,
    etaSeconds: null,
    createdMs: id,
  };
}

const doneClean: JobStatus = {
  kind: "done",
  placed: "D:\\Out",
  files: 1,
  bytes: 100,
  skipped: [],
  deleted: false,
  passwordUsed: false,
};

const doneSkipped: JobStatus = {
  ...doneClean,
  skipped: ["a.txt"],
};

describe("queueGroups", () => {
  it("groups jobs in canonical order, puts skipped-done in attention, and omits empty groups", () => {
    const groups = groupQueueJobs([
      makeJob(1, doneClean),
      makeJob(2, { kind: "queued" }),
      makeJob(3, { kind: "extracting" }),
      makeJob(4, { kind: "needsPassword", wrongAttempts: 0 }),
      makeJob(5, { kind: "paused" }),
      makeJob(6, doneSkipped),
      makeJob(7, { kind: "cancelled" }),
    ]);

    expect(groups.map((g) => [g.id, g.jobs.map((j) => j.id)])).toEqual([
      ["attention", [4, 6]],
      ["extracting", [3, 5]],
      ["waiting", [2]],
      ["finished", [1, 7]],
    ]);
    expect(shouldShowGroupHeaders(groups)).toBe(true);
  });

  it("hides headers when all jobs belong to one group", () => {
    const single = groupQueueJobs([makeJob(1, doneClean), makeJob(2, { kind: "cancelled" })]);
    expect(single).toHaveLength(1);
    expect(shouldShowGroupHeaders(single)).toBe(false);
  });

  it("collapses finished only when active, waiting, or attention groups exist", () => {
    const mixed = groupQueueJobs([makeJob(1, { kind: "extracting" }), makeJob(2, doneClean)]);
    expect(defaultCollapsedGroups(mixed)).toEqual({
      attention: false,
      extracting: false,
      waiting: false,
      finished: true,
    });

    const onlyFinished = groupQueueJobs([makeJob(1, doneClean)]);
    expect(defaultCollapsedGroups(onlyFinished)).toEqual({
      attention: false,
      extracting: false,
      waiting: false,
      finished: false,
    });
  });
});
