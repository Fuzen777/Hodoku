import { describe, expect, it } from "vitest";
import {
  breadcrumbsFor,
  buildBrowserRows,
  computeSelectionSummary,
  normalizeArchivePath,
  parentDirOf,
} from "./browseTree";
import type { ArchiveEntry } from "./types";

function entry(
  index: number,
  path: string,
  size: number,
  opts: Partial<ArchiveEntry> = {},
): ArchiveEntry {
  return {
    index,
    path,
    size,
    isDir: false,
    isSymlink: false,
    encrypted: false,
    ...opts,
  };
}

describe("browseTree", () => {
  const sampleEntries: ArchiveEntry[] = [
    entry(0, "docs\\chapter10.txt", 100),
    entry(1, "docs/chapter2.txt", 200),
    entry(2, "docs/sub/notes.md", 300),
    entry(3, "docs/link", 12, { isSymlink: true }),
    entry(4, "readme.txt", 50),
    entry(5, "empty-dir", 0, { isDir: true }),
  ];

  it("normalizes paths and builds breadcrumbs/parent dirs", () => {
    expect(normalizeArchivePath("./docs\\sub/")).toBe("docs/sub");
    expect(parentDirOf("docs/sub")).toBe("docs");
    expect(parentDirOf("docs")).toBe("");
    expect(breadcrumbsFor("docs/sub")).toEqual([
      { label: "docs", path: "docs" },
      { label: "sub", path: "docs/sub" },
    ]);
  });

  it("synthesizes virtual folders, puts folders first, and sorts naturally", () => {
    const rootRows = buildBrowserRows(sampleEntries, "", "");
    expect(rootRows.map((row) => [row.name, row.isDir, row.fileCount, row.size])).toEqual([
      ["docs", true, 3, 600],
      ["empty-dir", true, 0, 0],
      ["readme.txt", false, 1, 50],
    ]);

    const docsRows = buildBrowserRows(sampleEntries, "docs", "");
    expect(docsRows.map((row) => row.name)).toEqual([
      "sub",
      "chapter2.txt",
      "chapter10.txt",
      "link",
    ]);
  });

  it("filters recursively under current folder and populates parentHint", () => {
    const matches = buildBrowserRows(sampleEntries, "", "notes");
    expect(matches).toHaveLength(1);
    expect(matches[0].name).toBe("notes.md");
    expect(matches[0].parentHint).toBe("docs/sub");
  });

  it("computes selection summary without double-counting nested selections", () => {
    const summary = computeSelectionSummary(
      sampleEntries,
      new Set(["docs", "docs/sub/notes.md"]),
    );
    expect(summary).toEqual({
      selectedItems: 2,
      fileCount: 3,
      totalBytes: 600,
    });
  });
});
