import type { ArchiveEntry } from "./types";

export interface BrowserRow {
  path: string;
  name: string;
  parentHint: string | null;
  isDir: boolean;
  isSymlink: boolean;
  encrypted: boolean;
  size: number;
  fileCount: number;
  entryIndex: number | null;
}

export interface BreadcrumbItem {
  label: string;
  path: string;
}

export interface SelectionSummary {
  selectedItems: number;
  fileCount: number;
  totalBytes: number;
}

const naturalCollator = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: "base",
});

export function normalizeArchivePath(raw: string): string {
  return raw
    .replace(/\\/g, "/")
    .split("/")
    .filter((segment) => segment.length > 0 && segment !== ".")
    .join("/");
}

export function parentDirOf(dirPath: string): string {
  const norm = normalizeArchivePath(dirPath);
  const slash = norm.lastIndexOf("/");
  return slash === -1 ? "" : norm.slice(0, slash);
}

export function breadcrumbsFor(currentDir: string): BreadcrumbItem[] {
  const norm = normalizeArchivePath(currentDir);
  if (!norm) return [];
  const parts = norm.split("/");
  const items: BreadcrumbItem[] = [];
  let acc = "";
  for (const part of parts) {
    acc = acc ? `${acc}/${part}` : part;
    items.push({ label: part, path: acc });
  }
  return items;
}

function compareRows(a: BrowserRow, b: BrowserRow): number {
  if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
  const byName = naturalCollator.compare(a.name, b.name);
  if (byName !== 0) return byName;
  return naturalCollator.compare(a.path, b.path);
}

function folderPrefix(dir: string): string {
  const norm = normalizeArchivePath(dir);
  return norm ? `${norm}/` : "";
}

export function buildBrowserRows(
  entries: ArchiveEntry[],
  currentDir: string,
  filterQuery: string,
): BrowserRow[] {
  const baseDir = normalizeArchivePath(currentDir);
  const basePrefix = folderPrefix(baseDir);
  const trimmedFilter = filterQuery.trim().toLowerCase();

  // Track virtual/explicit folders and aggregate recursive file count + byte size.
  const folderStats = new Map<string, { size: number; fileCount: number; encrypted: boolean }>();
  const ensureFolder = (folderPath: string) => {
    let existing = folderStats.get(folderPath);
    if (!existing) {
      existing = { size: 0, fileCount: 0, encrypted: false };
      folderStats.set(folderPath, existing);
    }
    return existing;
  };

  interface NormalizedFile {
    path: string;
    name: string;
    size: number;
    isSymlink: boolean;
    encrypted: boolean;
    index: number;
  }

  const allFiles: NormalizedFile[] = [];

  for (const entry of entries) {
    const norm = normalizeArchivePath(entry.path);
    if (!norm) continue;
    if (entry.isDir) {
      const segments = norm.split("/");
      let acc = "";
      for (const seg of segments) {
        acc = acc ? `${acc}/${seg}` : seg;
        ensureFolder(acc);
      }
      continue;
    }

    const slash = norm.lastIndexOf("/");
    const name = slash === -1 ? norm : norm.slice(slash + 1);
    allFiles.push({
      path: norm,
      name,
      size: entry.size,
      isSymlink: entry.isSymlink,
      encrypted: entry.encrypted,
      index: entry.index,
    });

    if (slash !== -1) {
      const segments = norm.slice(0, slash).split("/");
      let acc = "";
      for (const seg of segments) {
        acc = acc ? `${acc}/${seg}` : seg;
        const stats = ensureFolder(acc);
        if (!entry.isSymlink) {
          stats.fileCount += 1;
          stats.size += entry.size;
        }
        if (entry.encrypted) {
          stats.encrypted = true;
        }
      }
    }
  }

  const rows: BrowserRow[] = [];

  if (trimmedFilter.length > 0) {
    for (const [folderPath, stats] of folderStats) {
      if (basePrefix && !folderPath.startsWith(basePrefix)) continue;
      if (folderPath === baseDir) continue;
      const rel = basePrefix ? folderPath.slice(basePrefix.length) : folderPath;
      const slash = rel.lastIndexOf("/");
      const name = slash === -1 ? rel : rel.slice(slash + 1);
      if (!name.toLowerCase().includes(trimmedFilter)) continue;
      rows.push({
        path: folderPath,
        name,
        parentHint: slash === -1 ? null : rel.slice(0, slash),
        isDir: true,
        isSymlink: false,
        encrypted: stats.encrypted,
        size: stats.size,
        fileCount: stats.fileCount,
        entryIndex: null,
      });
    }

    for (const file of allFiles) {
      if (basePrefix && !file.path.startsWith(basePrefix)) continue;
      const rel = basePrefix ? file.path.slice(basePrefix.length) : file.path;
      const slash = rel.lastIndexOf("/");
      if (
        !file.name.toLowerCase().includes(trimmedFilter) &&
        !rel.toLowerCase().includes(trimmedFilter)
      ) {
        continue;
      }
      rows.push({
        path: file.path,
        name: file.name,
        parentHint: slash === -1 ? null : rel.slice(0, slash),
        isDir: false,
        isSymlink: file.isSymlink,
        encrypted: file.encrypted,
        size: file.size,
        fileCount: file.isSymlink ? 0 : 1,
        entryIndex: file.index,
      });
    }

    return rows.sort(compareRows);
  }

  // Non-filtered direct children of `baseDir`.
  for (const [folderPath, stats] of folderStats) {
    if (basePrefix && !folderPath.startsWith(basePrefix)) continue;
    if (folderPath === baseDir) continue;
    const rel = basePrefix ? folderPath.slice(basePrefix.length) : folderPath;
    if (rel.includes("/")) continue;
    rows.push({
      path: folderPath,
      name: rel,
      parentHint: null,
      isDir: true,
      isSymlink: false,
      encrypted: stats.encrypted,
      size: stats.size,
      fileCount: stats.fileCount,
      entryIndex: null,
    });
  }

  for (const file of allFiles) {
    if (basePrefix && !file.path.startsWith(basePrefix)) continue;
    const rel = basePrefix ? file.path.slice(basePrefix.length) : file.path;
    if (rel.includes("/")) continue;
    rows.push({
      path: file.path,
      name: rel,
      parentHint: null,
      isDir: false,
      isSymlink: file.isSymlink,
      encrypted: file.encrypted,
      size: file.size,
      fileCount: file.isSymlink ? 0 : 1,
      entryIndex: file.index,
    });
  }

  return rows.sort(compareRows);
}

export function computeSelectionSummary(
  entries: ArchiveEntry[],
  selectedPaths: ReadonlySet<string>,
): SelectionSummary {
  if (selectedPaths.size === 0) {
    return { selectedItems: 0, fileCount: 0, totalBytes: 0 };
  }
  const exact = new Set<string>();
  const dirPrefixes: string[] = [];
  for (const raw of selectedPaths) {
    const norm = normalizeArchivePath(raw);
    if (!norm) continue;
    exact.add(norm);
    dirPrefixes.push(`${norm}/`);
  }

  const countedIndices = new Set<number>();
  let fileCount = 0;
  let totalBytes = 0;

  for (const entry of entries) {
    if (entry.isDir || entry.isSymlink) continue;
    const norm = normalizeArchivePath(entry.path);
    const matches =
      exact.has(norm) || dirPrefixes.some((prefix) => norm.startsWith(prefix));
    if (!matches || countedIndices.has(entry.index)) continue;
    countedIndices.add(entry.index);
    fileCount += 1;
    totalBytes += entry.size;
  }

  return {
    selectedItems: exact.size,
    fileCount,
    totalBytes,
  };
}
