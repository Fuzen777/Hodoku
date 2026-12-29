import type { ArchiveEntry } from "./types";

export interface BrowserRow {
  path: string;
  name: string;
  parentHint: string | null;
  isDir: boolean;
  isSymlink: boolean;
  encrypted: boolean;
  size: number;
  packedSize: number | null;
  modifiedMs: number | null;
  method: string | null;
  crc: string | null;
  fileCount: number;
  entryIndex: number | null;
  typeLabel: string;
  typeGroup: string;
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

export type SortKey = "name" | "type" | "size" | "packed" | "modified";
export type SortDir = "asc" | "desc";

export interface RowGroup {
  label: string;
  rows: BrowserRow[];
}

export interface ArchiveFolderNode {
  path: string;
  name: string;
  children: ArchiveFolderNode[];
}

const naturalCollator = new Intl.Collator(undefined, {
  numeric: true,
  sensitivity: "base",
});

const ARCHIVE_EXTS = new Set([
  "zip",
  "cbz",
  "rar",
  "cbr",
  "7z",
  "tar",
  "gz",
  "bz2",
  "xz",
  "zst",
  "iso",
  "cab",
  "wim",
  "tgz",
  "tbz2",
  "txz",
  "tzst",
]);

const COMPOUND_TAR_EXTS = [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tar.lz4", ".tar.lzma"];

export function isNestedArchiveName(name: string): boolean {
  const lower = name.toLowerCase();
  if (COMPOUND_TAR_EXTS.some((ext) => lower.endsWith(ext))) {
    return true;
  }
  const dot = lower.lastIndexOf(".");
  if (dot <= 0 || dot === lower.length - 1) return false;
  return ARCHIVE_EXTS.has(lower.slice(dot + 1));
}
const IMAGE_EXTS = new Set([
  "png",
  "jpg",
  "jpeg",
  "gif",
  "webp",
  "bmp",
  "svg",
  "ico",
  "avif",
  "tiff",
]);
const AUDIO_EXTS = new Set(["mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma"]);
const VIDEO_EXTS = new Set(["mp4", "mkv", "avi", "mov", "webm", "wmv", "m4v"]);
const DOC_EXTS = new Set([
  "txt",
  "md",
  "log",
  "pdf",
  "doc",
  "docx",
  "rtf",
  "csv",
  "ini",
  "cfg",
  "toml",
  "sha256",
]);
const CODE_EXTS = new Set([
  "rs",
  "ts",
  "tsx",
  "js",
  "jsx",
  "json",
  "yaml",
  "yml",
  "html",
  "css",
  "py",
  "ps1",
  "sh",
  "xml",
  "sql",
  "c",
  "cpp",
  "h",
  "go",
]);

const GROUP_ORDER = [
  "Folders",
  "Archives",
  "Videos",
  "Images",
  "Audio",
  "Documents",
  "Code",
  "Other Files",
];

export function fileTypeInfo(
  name: string,
  isDir: boolean,
  explicitFormat?: string,
): { label: string; group: string } {
  if (isDir) return { label: "Folder", group: "Folders" };
  if (explicitFormat) {
    return { label: `${explicitFormat} Archive`, group: "Archives" };
  }
  const dot = name.lastIndexOf(".");
  const ext = dot === -1 ? "" : name.slice(dot + 1).toLowerCase();
  if (!ext) return { label: "File", group: "Other Files" };
  const upper = ext.toUpperCase();
  if (ARCHIVE_EXTS.has(ext)) return { label: `${upper} Archive`, group: "Archives" };
  if (VIDEO_EXTS.has(ext)) return { label: `${upper} Video`, group: "Videos" };
  if (IMAGE_EXTS.has(ext)) return { label: `${upper} Image`, group: "Images" };
  if (AUDIO_EXTS.has(ext)) return { label: `${upper} Audio`, group: "Audio" };
  if (DOC_EXTS.has(ext)) return { label: `${upper} Document`, group: "Documents" };
  if (CODE_EXTS.has(ext)) return { label: `${upper} Source`, group: "Code" };
  return { label: `${upper} File`, group: "Other Files" };
}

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

export function splitWindowsPath(rawPath: string): BreadcrumbItem[] {
  const cleaned = rawPath.replace(/\//g, "\\").replace(/\\+$/, "");
  if (!cleaned) return [];
  const driveMatch = /^([A-Za-z]:)(?:\\(.*))?$/.exec(cleaned);
  if (driveMatch) {
    const drive = driveMatch[1];
    const items: BreadcrumbItem[] = [{ label: `${drive}\\`, path: `${drive}\\` }];
    const rest = driveMatch[2];
    if (rest) {
      let acc = drive;
      for (const seg of rest.split("\\").filter(Boolean)) {
        acc = `${acc}\\${seg}`;
        items.push({ label: seg, path: acc });
      }
    }
    return items;
  }
  return [{ label: cleaned, path: cleaned }];
}

function compareRows(a: BrowserRow, b: BrowserRow): number {
  if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
  const byName = naturalCollator.compare(a.name, b.name);
  if (byName !== 0) return byName;
  return naturalCollator.compare(a.path, b.path);
}

export function sortRows<
  T extends {
    typeGroup: string;
    isDir: boolean;
    name: string;
    path: string;
    typeLabel: string;
    size: number;
    packedSize: number | null;
    modifiedMs: number | null;
  },
>(rows: readonly T[], sortKey: SortKey, sortDir: SortDir, archivesFirst = false): T[] {
  const factor = sortDir === "asc" ? 1 : -1;
  return [...rows].sort((a, b) => {
    if (archivesFirst) {
      const archiveOrder = Number(b.typeGroup === "Archives") - Number(a.typeGroup === "Archives");
      if (archiveOrder) return archiveOrder;
    }
    if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
    let cmp = 0;
    switch (sortKey) {
      case "name":
        cmp = naturalCollator.compare(a.name, b.name);
        break;
      case "type":
        cmp = naturalCollator.compare(a.typeLabel, b.typeLabel);
        break;
      case "size":
        cmp = a.size - b.size;
        break;
      case "packed":
        cmp = (a.packedSize ?? -1) - (b.packedSize ?? -1);
        break;
      case "modified":
        cmp = (a.modifiedMs ?? -1) - (b.modifiedMs ?? -1);
        break;
    }
    if (cmp !== 0) return cmp * factor;
    const byName = naturalCollator.compare(a.name, b.name);
    if (byName !== 0) return byName;
    return naturalCollator.compare(a.path, b.path);
  });
}

export function groupRowsByType(rows: readonly BrowserRow[], archivesFirst = false): RowGroup[] {
  const buckets = new Map<string, BrowserRow[]>();
  for (const row of rows) {
    const group = row.isDir ? "Folders" : row.typeGroup;
    const list = buckets.get(group);
    if (list) {
      list.push(row);
    } else {
      buckets.set(group, [row]);
    }
  }
  const ordered: RowGroup[] = [];
  const order = archivesFirst ? ["Archives", "Folders", ...GROUP_ORDER.slice(2)] : GROUP_ORDER;
  for (const label of order) {
    const list = buckets.get(label);
    if (list && list.length > 0) {
      ordered.push({ label, rows: list });
    }
  }
  for (const [label, list] of buckets) {
    if (!GROUP_ORDER.includes(label) && list.length > 0) {
      ordered.push({ label, rows: list });
    }
  }
  return ordered;
}

export function buildArchiveFolderTree(entries: readonly ArchiveEntry[]): ArchiveFolderNode[] {
  const nodeMap = new Map<string, ArchiveFolderNode>();
  const roots: ArchiveFolderNode[] = [];

  const ensureNode = (folderPath: string): ArchiveFolderNode => {
    const existing = nodeMap.get(folderPath);
    if (existing) return existing;
    const slash = folderPath.lastIndexOf("/");
    const name = slash === -1 ? folderPath : folderPath.slice(slash + 1);
    const node: ArchiveFolderNode = { path: folderPath, name, children: [] };
    nodeMap.set(folderPath, node);
    if (slash === -1) {
      roots.push(node);
    } else {
      const parent = ensureNode(folderPath.slice(0, slash));
      parent.children.push(node);
    }
    return node;
  };

  for (const entry of entries) {
    const norm = normalizeArchivePath(entry.path);
    if (!norm) continue;
    const dirPart = entry.isDir
      ? norm
      : norm.includes("/")
        ? norm.slice(0, norm.lastIndexOf("/"))
        : "";
    if (!dirPart) continue;
    const segments = dirPart.split("/");
    let acc = "";
    for (const seg of segments) {
      acc = acc ? `${acc}/${seg}` : seg;
      ensureNode(acc);
    }
  }

  const sortRecursive = (list: ArchiveFolderNode[]) => {
    list.sort((a, b) => naturalCollator.compare(a.name, b.name));
    for (const node of list) {
      sortRecursive(node.children);
    }
  };
  sortRecursive(roots);
  return roots;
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

  const folderStats = new Map<
    string,
    {
      size: number;
      packedSize: number;
      hasPacked: boolean;
      modifiedMs: number | null;
      fileCount: number;
      encrypted: boolean;
    }
  >();
  const ensureFolder = (folderPath: string) => {
    let existing = folderStats.get(folderPath);
    if (!existing) {
      existing = {
        size: 0,
        packedSize: 0,
        hasPacked: false,
        modifiedMs: null,
        fileCount: 0,
        encrypted: false,
      };
      folderStats.set(folderPath, existing);
    }
    return existing;
  };

  interface NormalizedFile {
    path: string;
    name: string;
    size: number;
    packedSize: number | null;
    modifiedMs: number | null;
    method: string | null;
    crc: string | null;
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
        const stats = ensureFolder(acc);
        if (entry.modifiedMs !== undefined && acc === norm) {
          stats.modifiedMs = entry.modifiedMs;
        }
      }
      continue;
    }

    const slash = norm.lastIndexOf("/");
    const name = slash === -1 ? norm : norm.slice(slash + 1);
    allFiles.push({
      path: norm,
      name,
      size: entry.size,
      packedSize: entry.packedSize ?? null,
      modifiedMs: entry.modifiedMs ?? null,
      method: entry.method ?? null,
      crc: entry.crc ?? null,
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
          if (entry.packedSize !== undefined) {
            stats.packedSize += entry.packedSize;
            stats.hasPacked = true;
          }
        }
        if (entry.modifiedMs !== undefined) {
          stats.modifiedMs =
            stats.modifiedMs === null
              ? entry.modifiedMs
              : Math.max(stats.modifiedMs, entry.modifiedMs);
        }
        if (entry.encrypted) {
          stats.encrypted = true;
        }
      }
    }
  }

  const rows: BrowserRow[] = [];

  const pushFolder = (folderPath: string, name: string, parentHint: string | null) => {
    const stats = folderStats.get(folderPath)!;
    const type = fileTypeInfo(name, true);
    rows.push({
      path: folderPath,
      name,
      parentHint,
      isDir: true,
      isSymlink: false,
      encrypted: stats.encrypted,
      size: stats.size,
      packedSize: stats.hasPacked ? stats.packedSize : null,
      modifiedMs: stats.modifiedMs,
      method: null,
      crc: null,
      fileCount: stats.fileCount,
      entryIndex: null,
      typeLabel: type.label,
      typeGroup: type.group,
    });
  };

  const pushFile = (file: NormalizedFile, parentHint: string | null) => {
    const type = fileTypeInfo(file.name, false);
    rows.push({
      path: file.path,
      name: file.name,
      parentHint,
      isDir: false,
      isSymlink: file.isSymlink,
      encrypted: file.encrypted,
      size: file.size,
      packedSize: file.packedSize,
      modifiedMs: file.modifiedMs,
      method: file.method,
      crc: file.crc,
      fileCount: file.isSymlink ? 0 : 1,
      entryIndex: file.index,
      typeLabel: type.label,
      typeGroup: type.group,
    });
  };

  if (trimmedFilter.length > 0) {
    for (const folderPath of folderStats.keys()) {
      if (basePrefix && !folderPath.startsWith(basePrefix)) continue;
      if (folderPath === baseDir) continue;
      const rel = basePrefix ? folderPath.slice(basePrefix.length) : folderPath;
      const slash = rel.lastIndexOf("/");
      const name = slash === -1 ? rel : rel.slice(slash + 1);
      if (!name.toLowerCase().includes(trimmedFilter)) continue;
      pushFolder(folderPath, name, slash === -1 ? null : rel.slice(0, slash));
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
      pushFile(file, slash === -1 ? null : rel.slice(0, slash));
    }

    return rows.sort(compareRows);
  }

  for (const folderPath of folderStats.keys()) {
    if (basePrefix && !folderPath.startsWith(basePrefix)) continue;
    if (folderPath === baseDir) continue;
    const rel = basePrefix ? folderPath.slice(basePrefix.length) : folderPath;
    if (rel.includes("/")) continue;
    pushFolder(folderPath, rel, null);
  }

  for (const file of allFiles) {
    if (basePrefix && !file.path.startsWith(basePrefix)) continue;
    const rel = basePrefix ? file.path.slice(basePrefix.length) : file.path;
    if (rel.includes("/")) continue;
    pushFile(file, null);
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

export interface ListColumnsLayout {
  showType: boolean;
  showSize: boolean;
  showExtra: boolean; // Packed (archive) or Modified (folder)
  showAction: boolean; // Trailing open-file action button (archive only)
  gridTemplateColumns: string;
}

export const LIST_COL_HIDE_EXTRA_BELOW = 560;
export const LIST_COL_HIDE_TYPE_BELOW = 450;
export const LIST_COL_HIDE_SIZE_BELOW = 340;

export function computeListColumns(
  paneWidth: number | null,
  mode: "archive" | "folder",
): ListColumnsLayout {
  const width = paneWidth ?? Number.POSITIVE_INFINITY;
  const showExtra = width >= LIST_COL_HIDE_EXTRA_BELOW;
  const showType = width >= LIST_COL_HIDE_TYPE_BELOW;
  const showSize = width >= LIST_COL_HIDE_SIZE_BELOW;
  const showAction = mode === "archive";

  const tracks = ["28px", "minmax(0, 1fr)"];
  if (showType) tracks.push(mode === "archive" ? "104px" : "116px");
  if (showSize) tracks.push(mode === "archive" ? "80px" : "84px");
  if (showExtra) tracks.push(mode === "archive" ? "80px" : "126px");
  if (showAction) tracks.push("32px");

  return {
    showType,
    showSize,
    showExtra,
    showAction,
    gridTemplateColumns: tracks.join(" "),
  };
}
