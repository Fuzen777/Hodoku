import { describe, expect, it } from "vitest";
import type { ChangelogRelease } from "@fuzen/ui/core";
import { hasUnseenChangelog, resolvePostUpdateReleases } from "./whatsNew";

const SAMPLE_RELEASES: ChangelogRelease[] = [
  { version: "0.3.0", date: "2026-12-28", notice: null, intro: [], groups: [] },
  { version: "0.2.0", date: "2026-12-27", notice: null, intro: [], groups: [] },
  { version: "0.1.30", date: "2026-12-26", notice: null, intro: [], groups: [] },
];

describe("whatsNew helpers", () => {
  it("returns no unseen releases without a previous version", () => {
    expect(resolvePostUpdateReleases(SAMPLE_RELEASES, null, "0.2.0")).toEqual([]);
    expect(hasUnseenChangelog(SAMPLE_RELEASES, null, "0.2.0")).toBe(false);
  });

  it("returns no unseen releases when already on the latest version", () => {
    expect(resolvePostUpdateReleases(SAMPLE_RELEASES, "0.2.0", "0.2.0")).toEqual([]);
    expect(resolvePostUpdateReleases(SAMPLE_RELEASES, "0.3.0", "0.2.0")).toEqual([]);
    expect(hasUnseenChangelog(SAMPLE_RELEASES, "0.2.0", "0.2.0")).toBe(false);
  });

  it("returns releases strictly between previousVersion and currentVersion inclusive", () => {
    expect(resolvePostUpdateReleases(SAMPLE_RELEASES, "0.1.30", "0.2.0").map((r) => r.version)).toEqual([
      "0.2.0",
    ]);
    expect(resolvePostUpdateReleases(SAMPLE_RELEASES, "0.1.30", "0.3.0").map((r) => r.version)).toEqual([
      "0.3.0",
      "0.2.0",
    ]);
    expect(hasUnseenChangelog(SAMPLE_RELEASES, "0.1.30", "0.2.0")).toBe(true);
  });
});
