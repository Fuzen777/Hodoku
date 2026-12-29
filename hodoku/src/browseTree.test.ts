import { describe, expect, it } from "vitest";
import {
  breadcrumbsFor,
  buildArchiveFolderTree,
  buildBrowserRows,
  computeListColumns,
  computeSelectionSummary,
  groupRowsByType,
  normalizeArchivePath,
  parentDirOf,
  sortRows,
  splitWindowsPath,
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

  it("pins nested archives above folders in both directions and grouped views", () => {
    const rows = buildBrowserRows([
      entry(0, "a/file", 1), entry(1, "z.zip", 2), entry(2, "b.7z", 3), entry(3, "a.txt", 4),
    ], "", "");
    expect(sortRows(rows, "name", "asc", true).map(r => r.name)).toEqual(["b.7z", "z.zip", "a", "a.txt"]);
    expect(sortRows(rows, "name", "desc", true).map(r => r.name)).toEqual(["z.zip", "b.7z", "a", "a.txt"]);
    expect(groupRowsByType(rows, true).map(g => g.label)).toEqual(["Archives", "Folders", "Documents"]);
    expect(groupRowsByType(rows)[0].label).toBe("Folders");
  });

  it("sorts columns with folders pinned first, groups by type, and builds sidebar folder tree", () => {
    const mixed: ArchiveEntry[] = [
      entry(0, "movie.mkv", 500, { packedSize: 450 }),
      entry(1, "cover.png", 100, { packedSize: 80 }),
      entry(2, "assets/icons/app.png", 40, { packedSize: 30 }),
      entry(3, "readme.txt", 20, { packedSize: 10 }),
    ];
    const rows = buildBrowserRows(mixed, "", "");
    const bySizeDesc = sortRows(rows, "size", "desc");
    expect(bySizeDesc.map((r) => r.name)).toEqual(["assets", "movie.mkv", "cover.png", "readme.txt"]);

    const grouped = groupRowsByType(rows);
    expect(grouped.map((g) => g.label)).toEqual(["Folders", "Videos", "Images", "Documents"]);

    const tree = buildArchiveFolderTree(mixed);
    expect(tree).toEqual([
      {
        path: "assets",
        name: "assets",
        children: [{ path: "assets/icons", name: "icons", children: [] }],
      },
    ]);

    expect(splitWindowsPath("D:\\Archives\\Anime")).toEqual([
      { label: "D:\\", path: "D:\\" },
      { label: "Archives", path: "D:\\Archives" },
      { label: "Anime", path: "D:\\Archives\\Anime" },
    ]);
  });

  it("hides secondary list columns progressively so Name retains readable space", () => {
    expect(computeListColumns(null, "archive")).toEqual({
      showType: true,
      showSize: true,
      showExtra: true,
      showAction: true,
      gridTemplateColumns: "28px minmax(0, 1fr) 104px 80px 80px 32px",
    });
    expect(computeListColumns(700, "folder")).toEqual({
      showType: true,
      showSize: true,
      showExtra: true,
      showAction: false,
      gridTemplateColumns: "28px minmax(0, 1fr) 116px 84px 126px",
    });
    expect(computeListColumns(500, "archive")).toEqual({
      showType: true,
      showSize: true,
      showExtra: false,
      showAction: true,
      gridTemplateColumns: "28px minmax(0, 1fr) 104px 80px 32px",
    });
    expect(computeListColumns(400, "folder")).toEqual({
      showType: false,
      showSize: true,
      showExtra: false,
      showAction: false,
      gridTemplateColumns: "28px minmax(0, 1fr) 84px",
    });
    expect(computeListColumns(300, "archive")).toEqual({
      showType: false,
      showSize: false,
      showExtra: false,
      showAction: true,
      gridTemplateColumns: "28px minmax(0, 1fr) 32px",
    });
    expect(computeListColumns(300, "folder")).toEqual({
      showType: false,
      showSize: false,
      showExtra: false,
      showAction: false,
      gridTemplateColumns: "28px minmax(0, 1fr)",
    });
  });
});
