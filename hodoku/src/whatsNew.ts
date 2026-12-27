import {
  compareVersions,
  parseChangelog,
  releasesBetween,
  type ChangelogRelease,
} from "@fuzen/ui/core";

// Eagerly bundle root CHANGELOG.md when present; gracefully return empty string before first release.
const changelogModules = import.meta.glob<string>("../../CHANGELOG.md", {
  query: "?raw",
  import: "default",
  eager: true,
});

export function loadHodokuChangelog(): ChangelogRelease[] {
  const raw = Object.values(changelogModules)[0] ?? "";
  if (!raw.trim()) return [];
  return parseChangelog(raw);
}

export function resolvePostUpdateReleases(
  allReleases: readonly ChangelogRelease[],
  previousVersion: string | null,
  currentVersion: string,
): ChangelogRelease[] {
  if (!previousVersion || compareVersions(previousVersion, currentVersion) >= 0) {
    return [];
  }
  return releasesBetween(allReleases, previousVersion, currentVersion);
}

export function hasUnseenChangelog(
  allReleases: readonly ChangelogRelease[],
  previousVersion: string | null,
  currentVersion: string,
): boolean {
  return resolvePostUpdateReleases(allReleases, previousVersion, currentVersion).length > 0;
}
