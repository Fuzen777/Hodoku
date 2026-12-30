import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type MouseEvent as ReactMouseEvent,
} from "react";
import {
  AlertCircle,
  AlertTriangle,
  Archive,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ArrowUpDown,
  PanelsTopLeft,
  Check,
  Copy,
  ChevronDown,
  ChevronRight,
  ChevronUp,
  ExternalLink,
  Eye,
  EyeOff,
  FolderOpen,
  FolderSearch,
  KeyRound,
  Layers,
  LayoutGrid,
  List,
  Loader2,
  PanelLeft,
  PanelRight,
  RotateCcw,
  Search,
  ShieldCheck,
  Trash2,
  X,
} from "lucide-react";
import { useContextMenu, type ReactContextMenuEntry } from "@fuzen/ui/react";
import {
  breadcrumbsFor,
  buildArchiveFolderTree,
  buildBrowserRows,
  computeListColumns,
  computeSelectionSummary,
  fileTypeInfo,
  groupRowsByType,
  isNestedArchiveName,
  parentDirOf,
  sortRows,
  splitWindowsPath,
  type BrowserRow,
  type SortDir,
  type SortKey,
} from "../browseTree";
import { formatBytes, formatDateTime } from "../format";
import { strings } from "../strings";
import type {
  BrowseArchiveInfo,
  BrowseArchiveResponse,
  DirectoryListing,
  FsEntry,
  FsPlace,
  OpenEntryResponse,
  UnpackPlace,
} from "../types";
import { Button } from "./Button";
import { SegmentedControl } from "./SegmentedControl";
import { BrowseDetailsPane, type DetailsItem } from "./browse/BrowseDetailsPane";
import { EntryIcon } from "./browse/BrowseIcons";
import { BrowseSidebar } from "./browse/BrowseSidebar";
import { useMarquee } from "./browse/useMarquee";
import { QuickLook } from "./browse/QuickLook";
import { supportsPreview } from "./browse/previewFormat";

export interface BrowseTarget {
  path: string;
  seq: number;
  selectedArchives?: string[];
}

function isViewTemp(path: string) {
  return /(?:^|[\\/])hodoku-view-\d+(?:[\\/]|$)/i.test(path);
}

export interface ArchiveBrowserProps {
  onTestArchives?: (paths: string[]) => void;
  target: BrowseTarget | null;
  defaultPlace: UnpackPlace;
  defaultDelete: boolean;
  onBrowseArchive: (
    path: string,
    password?: string,
    saveForFuture?: boolean,
  ) => Promise<BrowseArchiveResponse>;
  onOpenEntry: (
    archivePath: string,
    entryIndex: number,
    password?: string,
    saveForFuture?: boolean,
  ) => Promise<OpenEntryResponse>;
  onExtractSelected: (
    archivePath: string,
    selectedPaths: string[],
    stripPrefix: string | null,
    targetFolder: string,
  ) => Promise<number>;
  onExtractAll: (
    archivePath: string,
    place: UnpackPlace,
    deleteAfter: boolean,
    targetFolder: string | null,
  ) => Promise<void>;
  onPickArchive: () => Promise<string | null>;
  onPickFolder: (defaultPath?: string) => Promise<string | null>;
  onChooseAnother: (path: string) => void;
  onErrorToast: (message: string) => void;
  onListPlaces?: () => Promise<FsPlace[]>;
  onListDirectory?: (path: string) => Promise<DirectoryListing>;
  onExtractFolderArchives?: (
    paths: string[],
    place: UnpackPlace,
    deleteAfter: boolean,
  ) => void;
  onRevealInExplorer?: (path: string) => Promise<void>;
}

interface LockedState {
  archivePath: string;
  name: string;
  format: string;
  folder: string;
  partsCount: number;
  sizeBytes: number;
  tried: number;
  wrongAttempt: boolean;
}

interface PendingOpenPassword {
  entryIndex: number;
  name: string;
  wrongAttempt: boolean;
}

interface NestedArchiveFrame {
  archivePath: string;
  name: string;
  folder: string;
  returnDir: string;
}

function sameParentFrames(
  first: readonly NestedArchiveFrame[],
  second: readonly NestedArchiveFrame[],
): boolean {
  if (first.length !== second.length) return false;
  return first.every(
    (frame, idx) =>
      frame.archivePath === second[idx].archivePath && frame.returnDir === second[idx].returnDir,
  );
}

type HistoryEntry =
  | { kind: "folder"; path: string }
  | {
      kind: "archive";
      archivePath: string;
      innerDir: string;
      parentFrames: NestedArchiveFrame[];
    };

interface BrowserPrefs {
  sidebarOpen: boolean;
  sidebarWidth: number;
  detailsOpen: boolean;
  viewMode: "list" | "grid" | "tiles";
  groupByType: boolean;
  archivesFirst: boolean;
  sortKey: SortKey;
  sortDir: SortDir;
  lastFolder: string | null;
}

const PREFS_KEY = "hodoku.browse.prefs.v1";

const DEFAULT_PREFS: BrowserPrefs = {
  sidebarOpen: true,
  sidebarWidth: 230,
  detailsOpen: true,
  viewMode: "tiles",
  groupByType: true,
  archivesFirst: false,
  sortKey: "name",
  sortDir: "asc",
  lastFolder: null,
};

function loadPrefs(): BrowserPrefs {
  try {
    const raw = window.localStorage.getItem(PREFS_KEY);
    if (!raw) return DEFAULT_PREFS;
    const parsed = JSON.parse(raw) as Partial<BrowserPrefs>;
    return {
      sidebarOpen: typeof parsed.sidebarOpen === "boolean" ? parsed.sidebarOpen : true,
      sidebarWidth:
        typeof parsed.sidebarWidth === "number"
          ? Math.min(420, Math.max(180, parsed.sidebarWidth))
          : 230,
      detailsOpen: typeof parsed.detailsOpen === "boolean" ? parsed.detailsOpen : true,
      viewMode: parsed.viewMode === "grid" || parsed.viewMode === "list" ? parsed.viewMode : "tiles",
      groupByType: parsed.groupByType !== false,
      archivesFirst: parsed.archivesFirst === true,
      sortKey:
        parsed.sortKey === "name" ||
        parsed.sortKey === "type" ||
        parsed.sortKey === "size" ||
        parsed.sortKey === "packed" ||
        parsed.sortKey === "modified"
          ? parsed.sortKey
          : "name",
      sortDir: parsed.sortDir === "desc" ? "desc" : "asc",
      lastFolder: typeof parsed.lastFolder === "string" ? parsed.lastFolder : null,
    };
  } catch {
    return DEFAULT_PREFS;
  }
}

function savePrefs(prefs: BrowserPrefs) {
  try {
    window.localStorage.setItem(PREFS_KEY, JSON.stringify(prefs));
  } catch {
    // Ignore storage quota or sandbox restrictions.
  }
}

const PLACE_OPTIONS = [
  { value: "smart" as const, label: strings.staged.placeSmart, tooltip: strings.staged.placeSmartHint },
  { value: "archiveFolder" as const, label: strings.staged.placeFolder, tooltip: strings.staged.placeFolderHint },
  { value: "inPlace" as const, label: strings.staged.placeHere, tooltip: strings.staged.placeHereHint },
];

const NOOP_PLACES = async (): Promise<FsPlace[]> => [];
const NOOP_DIR = async (path: string): Promise<DirectoryListing> => ({
  path,
  parent: null,
  entries: [],
});

interface UnifiedRow {
  kind: "folder" | "archive-file" | "archive-dir" | "archive-entry";
  key: string;
  name: string;
  path: string;
  isDir: boolean;
  isSymlink: boolean;
  isArchive: boolean;
  encrypted: boolean;
  size: number;
  packedSize: number | null;
  modifiedMs: number | null;
  method: string | null;
  crc: string | null;
  typeLabel: string;
  typeGroup: string;
  parentHint: string | null;
  fileCount: number;
  entryIndex: number | null;
  partsCount?: number;
  fsEntry?: FsEntry;
  archiveRow?: BrowserRow;
}

export function ArchiveBrowser({
  target,
  defaultPlace,
  defaultDelete,
  onBrowseArchive,
  onOpenEntry,
  onExtractSelected,
  onExtractAll,
  onPickArchive,
  onPickFolder,
  onChooseAnother,
  onErrorToast,
  onListPlaces = NOOP_PLACES,
  onListDirectory = NOOP_DIR,
  onExtractFolderArchives,
  onTestArchives,
  onRevealInExplorer,
}: ArchiveBrowserProps) {
  const { openContextMenu } = useContextMenu();
  const [prefs, setPrefs] = useState<BrowserPrefs>(loadPrefs);
  const updatePrefs = useCallback((patch: Partial<BrowserPrefs>) => {
    setPrefs((prev) => {
      const next = { ...prev, ...patch };
      savePrefs(next);
      return next;
    });
  }, []);

  const [places, setPlaces] = useState<FsPlace[]>([]);
  const [folderListing, setFolderListing] = useState<DirectoryListing | null>(null);
  const [folderLoading, setFolderLoading] = useState(false);
  const [folderError, setFolderError] = useState<string | null>(null);

  const [loading, setLoading] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [archive, setArchive] = useState<BrowseArchiveInfo | null>(null);
  const [locked, setLocked] = useState<LockedState | null>(null);
  const [parentFrames, setParentFrames] = useState<NestedArchiveFrame[]>([]);
  const [failedArchive, setFailedArchive] = useState<{
    path: string;
    parentFrames: NestedArchiveFrame[];
  } | null>(null);
  const [mode, setMode] = useState<"empty" | "folder" | "archive">("empty");

  const [currentDir, setCurrentDir] = useState("");
  const [filterQuery, setFilterQuery] = useState("");
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(() => new Set());
  const marquee = useMarquee(selectedPaths, setSelectedPaths);
  const [largePreview, setLargePreview] = useState(false);
  const [lastClickedKey, setLastClickedKey] = useState<string | null>(null);
  const [openingIndex, setOpeningIndex] = useState<number | null>(null);

  const [history, setHistory] = useState<HistoryEntry[]>([]);
  const [historyIndex, setHistoryIndex] = useState(-1);

  const [extractDrawerOpen, setExtractDrawerOpen] = useState(false);
  const [place, setPlace] = useState<UnpackPlace>(defaultPlace);
  const [deleteAfter, setDeleteAfter] = useState(defaultDelete);
  const [targetFolder, setTargetFolder] = useState<string | null>(null);
  const [extractingSelected, setExtractingSelected] = useState(false);

  const [lockedPassword, setLockedPassword] = useState("");
  const [lockedShowPw, setLockedShowPw] = useState(false);
  const [lockedSavePw, setLockedSavePw] = useState(true);
  const [unlocking, setUnlocking] = useState(false);

  const [pendingOpenPw, setPendingOpenPw] = useState<PendingOpenPassword | null>(null);
  const [openFilePassword, setOpenFilePassword] = useState("");
  const [openFileShowPw, setOpenFileShowPw] = useState(false);
  const [openFileSavePw, setOpenFileSavePw] = useState(true);
  const [unlockingFile, setUnlockingFile] = useState(false);

  const requestSeqRef = useRef(0);
  const folderSeqRef = useRef(0);
  const historyIndexRef = useRef(-1);
  const lastTargetSeqRef = useRef<number | null>(null);
  const targetRef = useRef<BrowseTarget | null>(target);
  const hasNavigatedRef = useRef(false);
  const placesLoadedRef = useRef(false);
  const selectAllRef = useRef<HTMLInputElement | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const centerPaneRef = useRef<HTMLDivElement | null>(null);
  const [paneWidth, setPaneWidth] = useState<number | null>(null);

  useEffect(() => {
    targetRef.current = target;
  }, [target]);

  useEffect(() => {
    const el = centerPaneRef.current;
    if (!el) return;
    const measure = (width: number) => {
      if (width > 0) {
        setPaneWidth(width);
      }
    };
    measure(el.getBoundingClientRect().width);
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      for (const entry of entries) {
        measure(entry.contentRect.width);
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const pushHistory = useCallback((entry: HistoryEntry) => {
    setHistory((prev) => {
      const sliced = prev.slice(0, historyIndexRef.current + 1);
      const last = sliced[sliced.length - 1];
      if (
        last &&
        last.kind === entry.kind &&
        ((last.kind === "folder" && entry.kind === "folder" && last.path === entry.path) ||
          (last.kind === "archive" &&
            entry.kind === "archive" &&
            last.archivePath === entry.archivePath &&
            last.innerDir === entry.innerDir &&
            sameParentFrames(last.parentFrames, entry.parentFrames)))
      ) {
        return prev;
      }
      const next = [...sliced, entry];
      const nextIdx = next.length - 1;
      historyIndexRef.current = nextIdx;
      setHistoryIndex(nextIdx);
      return next;
    });
  }, []);

  const loadFolder = useCallback(
    async (folderPath: string, recordHistory = true, selectedArchives?: string[], fallback?: string) => {
      hasNavigatedRef.current = true;
      requestSeqRef.current += 1;
      setLoading(false);
      setUnlocking(false);
      const seq = (folderSeqRef.current += 1);
      setFolderLoading(true);
      setFolderError(null);
      setMode("folder");
      setArchive(null);
      setLocked(null);
      setParentFrames([]);
      setFailedArchive(null);
      setErrorMessage(null);
      setPendingOpenPw(null);
      setExtractDrawerOpen(false);
      setSelectedPaths(new Set());
      setLastClickedKey(null);
      setFilterQuery("");
      try {
        const listing = await onListDirectory(folderPath).catch((error) => {
          if (fallback && fallback !== folderPath && folderSeqRef.current === seq) {
            return onListDirectory(fallback);
          }
          throw error;
        });
        if (folderSeqRef.current !== seq) return;
        setFolderListing(listing);
        if (!isViewTemp(listing.path)) updatePrefs({ lastFolder: listing.path });
        if (selectedArchives) {
          const wanted = new Set(selectedArchives.map((path) => path.toLowerCase()));
          setSelectedPaths(new Set(listing.entries
            .filter((entry) => entry.kind === "archive" && wanted.has(entry.path.toLowerCase()))
            .map((entry) => entry.path)));
        }
        if (recordHistory) {
          pushHistory({ kind: "folder", path: listing.path });
        }
      } catch (err) {
        if (folderSeqRef.current !== seq) return;
        setFolderError(err instanceof Error ? err.message : strings.browse.folderLoadError);
        setFolderListing(null);
      } finally {
        if (folderSeqRef.current === seq) {
          setFolderLoading(false);
        }
      }
    },
    [onListDirectory, pushHistory, updatePrefs],
  );

  const loadArchive = useCallback(
    async (
      path: string,
      password?: string,
      saveForFuture?: boolean,
      isUnlock = false,
      recordHistory = true,
      initialInnerDir = "",
      nextParentFrames: NestedArchiveFrame[] = [],
    ) => {
      hasNavigatedRef.current = true;
      const seq = (requestSeqRef.current += 1);
      folderSeqRef.current += 1;
      setFolderLoading(false);
      if (isUnlock) {
        setUnlocking(true);
      } else {
        setMode("archive");
        setParentFrames(nextParentFrames);
        setFailedArchive(null);
        setLoading(true);
        setErrorMessage(null);
        setFolderError(null);
        setPendingOpenPw(null);
        setOpenFilePassword("");
        setExtractDrawerOpen(false);
      }
      try {
        const res = await onBrowseArchive(path, password, saveForFuture);
        if (requestSeqRef.current !== seq) return;
        if (res.kind === "opened") {
          setArchive(res);
          setLocked(null);
          setLockedPassword("");
          setCurrentDir(initialInnerDir);
          setFilterQuery("");
          setSelectedPaths(new Set());
          setLastClickedKey(null);
          setTargetFolder(null);
          setPlace(defaultPlace);
          setDeleteAfter(nextParentFrames.length > 0 ? false : defaultDelete);
          if (recordHistory) {
            pushHistory({
              kind: "archive",
              archivePath: res.archivePath,
              innerDir: initialInnerDir,
              parentFrames: nextParentFrames,
            });
          }
        } else {
          setArchive(null);
          setLocked({
            archivePath: res.archivePath,
            name: res.name,
            format: res.format,
            folder: res.folder,
            partsCount: res.partsCount,
            sizeBytes: res.sizeBytes,
            tried: res.tried,
            wrongAttempt: res.wrongAttempt,
          });
        }
      } catch (err) {
        if (requestSeqRef.current !== seq) return;
        const message = err instanceof Error ? err.message : String(err);
        setArchive(null);
        setLocked(null);
        setFailedArchive({
          path,
          parentFrames: isUnlock ? parentFrames : nextParentFrames,
        });
        setErrorMessage(message);
      } finally {
        if (requestSeqRef.current === seq) {
          setLoading(false);
          setUnlocking(false);
        }
      }
    },
    [defaultDelete, defaultPlace, onBrowseArchive, parentFrames, pushHistory],
  );

  // Load places once on mount and auto-open last folder / first Quick Access place if no target.
  useEffect(() => {
    if (placesLoadedRef.current) return;
    let active = true;
    const timer = window.setTimeout(() => {
      void onListPlaces().then((loaded) => {
        if (!active) return;
        placesLoadedRef.current = true;
        setPlaces(loaded);
        if (!targetRef.current && !hasNavigatedRef.current && loaded.length > 0) {
          const saved = loadPrefs().lastFolder;
          const initial = saved && !isViewTemp(saved) ? saved : loaded[0].path;
          void loadFolder(initial, true, undefined, loaded[0].path);
        }
      });
    }, 0);
    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [loadFolder, onListPlaces]);

  useEffect(() => {
    if (!target) return;
    if (lastTargetSeqRef.current === target.seq) return;
    const timer = window.setTimeout(() => {
      if (lastTargetSeqRef.current === target.seq) return;
      lastTargetSeqRef.current = target.seq;
      if (target.selectedArchives) {
        void loadFolder(target.path, true, target.selectedArchives);
      } else {
        void loadArchive(target.path);
      }
    }, 0);
    return () => window.clearTimeout(timer);
  }, [target, loadArchive, loadFolder]);

  const isNested = parentFrames.length > 0;
  const missingPart = mode === "archive" && archive ? (archive.missingPart ?? null) : null;
  const effectiveArchiveFolder = isNested
    ? parentFrames[0].folder
    : (archive?.folder ?? locked?.folder ?? "");

  const navigateToDir = useCallback(
    (nextDir: string, recordHistory = true) => {
      setCurrentDir(nextDir);
      setFilterQuery("");
      setSelectedPaths(new Set());
      setLastClickedKey(null);
      if (recordHistory && archive) {
        pushHistory({
          kind: "archive",
          archivePath: archive.archivePath,
          innerDir: nextDir,
          parentFrames,
        });
      }
    },
    [archive, parentFrames, pushHistory],
  );

  const navigateHistory = useCallback(
    (delta: -1 | 1) => {
      const nextIdx = historyIndex + delta;
      if (nextIdx < 0 || nextIdx >= history.length) return;
      const entry = history[nextIdx];
      historyIndexRef.current = nextIdx;
      setHistoryIndex(nextIdx);
      if (entry.kind === "folder") {
        void loadFolder(entry.path, false);
      } else if (
        archive &&
        archive.archivePath === entry.archivePath &&
        sameParentFrames(parentFrames, entry.parentFrames)
      ) {
        navigateToDir(entry.innerDir, false);
      } else {
        void loadArchive(
          entry.archivePath,
          undefined,
          undefined,
          false,
          false,
          entry.innerDir,
          entry.parentFrames,
        );
      }
    },
    [archive, history, historyIndex, loadArchive, loadFolder, navigateToDir, parentFrames],
  );

  const handleUp = useCallback(() => {
    if (mode === "archive") {
      if (archive && currentDir) {
        navigateToDir(parentDirOf(currentDir));
      } else if (parentFrames.length > 0) {
        const parent = parentFrames[parentFrames.length - 1];
        void loadArchive(
          parent.archivePath,
          undefined,
          undefined,
          false,
          true,
          parent.returnDir,
          parentFrames.slice(0, -1),
        );
      } else if (effectiveArchiveFolder) {
        void loadFolder(effectiveArchiveFolder);
      }
    } else if (mode === "folder" && folderListing?.parent) {
      void loadFolder(folderListing.parent);
    }
  }, [
    archive,
    currentDir,
    effectiveArchiveFolder,
    folderListing,
    loadArchive,
    loadFolder,
    mode,
    navigateToDir,
    parentFrames,
  ]);

  const archiveFolderTree = useMemo(
    () => (archive ? buildArchiveFolderTree(archive.entries) : []),
    [archive],
  );

  const unifiedRows = useMemo<UnifiedRow[]>(() => {
    if (mode === "archive" && archive) {
      const built = buildBrowserRows(archive.entries, currentDir, filterQuery);
      const sorted = sortRows(built, prefs.sortKey, prefs.sortDir, prefs.archivesFirst);
      return sorted.map((row) => ({
        kind: row.isDir ? "archive-dir" : "archive-entry",
        key: row.path,
        name: row.name,
        path: row.path,
        isDir: row.isDir,
        isSymlink: row.isSymlink,
        isArchive: !row.isDir && !row.isSymlink && isNestedArchiveName(row.name),
        encrypted: row.encrypted,
        size: row.size,
        packedSize: row.packedSize,
        modifiedMs: row.modifiedMs,
        method: row.method,
        crc: row.crc,
        typeLabel: row.typeLabel,
        typeGroup: row.typeGroup,
        parentHint: row.parentHint,
        fileCount: row.fileCount,
        entryIndex: row.entryIndex,
        archiveRow: row,
      }));
    }
    if (mode === "folder" && folderListing) {
      const q = filterQuery.trim().toLowerCase();
      const filtered = q
        ? folderListing.entries.filter((entry) => entry.name.toLowerCase().includes(q))
        : folderListing.entries;
      const mapped: UnifiedRow[] = filtered.map((entry) => {
        const isDir = entry.kind === "folder";
        const type = fileTypeInfo(entry.name, isDir, entry.format);
        return {
          kind: isDir ? "folder" : "archive-file",
          key: entry.path,
          name: entry.name,
          path: entry.path,
          isDir,
          isSymlink: false,
          isArchive: entry.kind === "archive",
          encrypted: false,
          size: entry.sizeBytes ?? 0,
          packedSize: null,
          modifiedMs: entry.modifiedMs ?? null,
          method: null,
          crc: null,
          typeLabel: type.label,
          typeGroup: type.group,
          parentHint: null,
          fileCount: isDir ? 0 : 1,
          entryIndex: null,
          partsCount: entry.partsCount,
          fsEntry: entry,
        };
      });
      return sortRows(mapped, prefs.sortKey, prefs.sortDir, prefs.archivesFirst);
    }
    return [];
  }, [archive, currentDir, filterQuery, folderListing, mode, prefs.sortDir, prefs.sortKey, prefs.archivesFirst]);

  const groupedRows = useMemo(() => {
    if (!prefs.groupByType) return null;
    const browserLike: BrowserRow[] = unifiedRows.map((u) => ({
      path: u.path,
      name: u.name,
      parentHint: u.parentHint,
      isDir: u.isDir,
      isSymlink: u.isSymlink,
      encrypted: u.encrypted,
      size: u.size,
      packedSize: u.packedSize,
      modifiedMs: u.modifiedMs,
      method: u.method,
      crc: u.crc,
      fileCount: u.fileCount,
      entryIndex: u.entryIndex,
      typeLabel: u.typeLabel,
      typeGroup: u.typeGroup,
    }));
    const rowByKey = new Map(unifiedRows.map((u) => [u.key, u]));
    return groupRowsByType(browserLike, prefs.archivesFirst).map((group) => ({
      label: group.label,
      rows: group.rows.map((r) => rowByKey.get(r.path)!).filter(Boolean),
    }));
  }, [prefs.groupByType, prefs.archivesFirst, unifiedRows]);

  const selectableRows = useMemo(
    () => (groupedRows?.flatMap((group) => group.rows) ?? unifiedRows).filter((row) => !row.isSymlink),
    [groupedRows, unifiedRows],
  );

  const selectedFolderArchives = useMemo(
    () =>
      unifiedRows
        .filter((r) => r.kind === "archive-file" && selectedPaths.has(r.key))
        .map((r) => r.path),
    [selectedPaths, unifiedRows],
  );

  const selectionSummary = useMemo(() => {
    if (mode === "archive" && archive) {
      return computeSelectionSummary(archive.entries, selectedPaths);
    }
    return {
      selectedItems: selectedPaths.size,
      fileCount: selectedFolderArchives.length,
      totalBytes: unifiedRows
        .filter((r) => r.isArchive && selectedPaths.has(r.key))
        .reduce((acc, r) => acc + r.size, 0),
    };
  }, [archive, mode, selectedFolderArchives.length, selectedPaths, unifiedRows]);

  const allVisibleSelected =
    selectableRows.length > 0 && selectableRows.every((row) => selectedPaths.has(row.key));
  const someVisibleSelected =
    !allVisibleSelected && selectableRows.some((row) => selectedPaths.has(row.key));

  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate = someVisibleSelected;
    }
  }, [someVisibleSelected]);

  const activeDetailsItem = useMemo<DetailsItem | null>(() => {
    if (selectedPaths.size !== 1) return null;
    const onlyKey = Array.from(selectedPaths)[0];
    const row = unifiedRows.find((r) => r.key === onlyKey);
    if (!row) return null;
    return {
      name: row.name,
      path: row.path,
      isDir: row.isDir,
      isSymlink: row.isSymlink,
      isArchive: row.isArchive,
      typeLabel: row.typeLabel,
      size: row.isDir && mode === "folder" ? null : row.size,
      packedSize: row.packedSize,
      modifiedMs: row.modifiedMs,
      method: row.method,
      crc: row.crc,
      encrypted: row.encrypted,
      partsCount: row.partsCount,
    };
  }, [mode, selectedPaths, unifiedRows]);

  const handleSortClick = (key: SortKey) => {
    if (prefs.sortKey === key) {
      updatePrefs({ sortDir: prefs.sortDir === "asc" ? "desc" : "asc" });
    } else {
      updatePrefs({ sortKey: key, sortDir: "asc" });
    }
  };

  const toggleRowCheckbox = (key: string) => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
    setLastClickedKey(key);
  };

  const handleRowClick = (row: UnifiedRow, event: ReactMouseEvent) => {
    if (row.isSymlink) return;
    if (event.shiftKey && lastClickedKey) {
      const keys = selectableRows.map((r) => r.key);
      const start = keys.indexOf(lastClickedKey);
      const end = keys.indexOf(row.key);
      if (start !== -1 && end !== -1) {
        const [lo, hi] = start < end ? [start, end] : [end, start];
        const next = new Set(event.ctrlKey || event.metaKey ? selectedPaths : []);
        for (let i = lo; i <= hi; i += 1) {
          next.add(keys[i]);
        }
        setSelectedPaths(next);
        return;
      }
    }
    if (event.ctrlKey || event.metaKey) {
      toggleRowCheckbox(row.key);
      return;
    }
    setSelectedPaths(new Set([row.key]));
    setLastClickedKey(row.key);
  };

  const toggleSelectAllVisible = () => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (allVisibleSelected) {
        for (const row of selectableRows) next.delete(row.key);
      } else {
        for (const row of selectableRows) next.add(row.key);
      }
      return next;
    });
  };

  const handleOpenFile = async (
    row: BrowserRow,
    password?: string,
    saveForFuture?: boolean,
  ) => {
    if (!archive || row.isDir || row.isSymlink || row.entryIndex === null) return;
    setOpeningIndex(row.entryIndex);
    try {
      const res = await onOpenEntry(archive.archivePath, row.entryIndex, password, saveForFuture);
      if (res.kind === "nestedArchive") {
        setPendingOpenPw(null);
        setOpenFilePassword("");
        const nextParents: NestedArchiveFrame[] = [
          ...parentFrames,
          {
            archivePath: archive.archivePath,
            name: archive.name,
            folder: archive.folder,
            returnDir: currentDir,
          },
        ];
        void loadArchive(res.path, undefined, undefined, false, true, "", nextParents);
      } else if (res.kind === "opened") {
        setPendingOpenPw(null);
        setOpenFilePassword("");
        if (res.unlocked && !archive.unlocked) {
          setArchive((prev) => (prev ? { ...prev, unlocked: true } : prev));
        }
      } else {
        setPendingOpenPw({
          entryIndex: row.entryIndex,
          name: row.name,
          wrongAttempt: res.wrongAttempt,
        });
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : strings.browse.openErrorToast;
      onErrorToast(msg);
    } finally {
      setOpeningIndex(null);
    }
  };

  const handleRowDoubleClick = (row: UnifiedRow) => {
    if (row.kind === "folder") {
      void loadFolder(row.path);
    } else if (row.kind === "archive-file") {
      void loadArchive(row.path);
    } else if (row.kind === "archive-dir") {
      navigateToDir(row.path);
    } else if (row.archiveRow && !row.isSymlink) {
      void handleOpenFile(row.archiveRow);
    }
  };

  const handleExtractSelectedTo = async (destination: string, overridePaths?: string[]) => {
    const paths = overridePaths ?? Array.from(selectedPaths);
    if (!archive || paths.length === 0) return;
    setExtractingSelected(true);
    try {
      await onExtractSelected(archive.archivePath, paths, currentDir || null, destination);
      setSelectedPaths(new Set());
    } catch (err) {
      const msg = err instanceof Error ? err.message : strings.browse.extractErrorToast;
      onErrorToast(msg);
    } finally {
      setExtractingSelected(false);
    }
  };

  const handlePickAndExtractSelected = async (overridePaths?: string[]) => {
    if (!archive) return;
    const chosen = await onPickFolder(effectiveArchiveFolder);
    if (!chosen) return;
    await handleExtractSelectedTo(chosen, overridePaths);
  };

  const handleRowContextMenu = (row: UnifiedRow, event: ReactMouseEvent) => {
    event.preventDefault();
    event.stopPropagation();

    const effectiveSelection = selectedPaths.has(row.key)
      ? Array.from(selectedPaths)
      : [row.key];
    if (!selectedPaths.has(row.key) && !row.isSymlink) {
      setSelectedPaths(new Set([row.key]));
      setLastClickedKey(row.key);
    }

    const items: ReactContextMenuEntry[] = [];
    if (mode === "folder") {
      if (row.isDir) {
        items.push({
          id: "open-folder",
          label: strings.browse.openFolder,
          icon: <FolderOpen className="size-3.5" />,
          onSelect: () => void loadFolder(row.path),
        });
      } else if (row.isArchive) {
        const targetPaths = unifiedRows
          .filter((r) => r.isArchive && effectiveSelection.includes(r.key))
          .map((r) => r.path);
        items.push({
          id: "browse-contents",
          label: strings.browse.browseContents,
          icon: <FolderSearch className="size-3.5" />,
          onSelect: () => void loadArchive(row.path),
        });
        if (onTestArchives && targetPaths.length) {
          items.push({ id: "test", label: strings.browse.testArchive,
            onSelect: () => onTestArchives(targetPaths) });
        }
        if (onExtractFolderArchives && targetPaths.length > 0) {
          items.push({ type: "separator" });
          items.push({
            id: "extract-smart",
            label: strings.browse.extractSmart,
            icon: <Archive className="size-3.5" />,
            onSelect: () => onExtractFolderArchives(targetPaths, "smart", false),
          });
          items.push({
            id: "extract-folder",
            label: strings.browse.extractToFolder,
            onSelect: () => onExtractFolderArchives(targetPaths, "archiveFolder", false),
          });
          items.push({
            id: "extract-here",
            label: strings.browse.extractHere,
            onSelect: () => onExtractFolderArchives(targetPaths, "inPlace", false),
          });
          items.push({ type: "separator" });
          items.push({
            id: "extract-delete",
            label: strings.browse.extractSmartDelete,
            icon: <Trash2 className="size-3.5" />,
            danger: true,
            onSelect: () => onExtractFolderArchives(targetPaths, "smart", true),
          });
        }
      }
      if (onRevealInExplorer) {
        items.push({ type: "separator" });
        items.push({
          id: "reveal",
          label: strings.browse.showInExplorer,
          icon: <ExternalLink className="size-3.5" />,
          onSelect: () => void onRevealInExplorer(row.path),
        });
      }
    } else if (mode === "archive" && archive) {
      if (onTestArchives) items.push({ id: "test", label: strings.browse.testArchive,
        onSelect: () => onTestArchives([archive.archivePath]) });
      if (row.isDir) {
        items.push({
          id: "open-inner-folder",
          label: strings.browse.openFolder,
          icon: <FolderOpen className="size-3.5" />,
          onSelect: () => navigateToDir(row.path),
        });
      } else if (!row.isSymlink && row.archiveRow) {
        items.push({
          id: "open-file",
          label: row.isArchive ? strings.browse.browseContents : strings.browse.openFile,
          icon: row.isArchive ? (
            <FolderSearch className="size-3.5" />
          ) : (
            <ExternalLink className="size-3.5" />
          ),
          onSelect: () => void handleOpenFile(row.archiveRow!),
        });
      }
      if (!row.isSymlink) {
        items.push({ type: "separator" });
        items.push({
          id: "extract-sel-here",
          label: strings.browse.extractSelectedHere,
          onSelect: () => void handleExtractSelectedTo(effectiveArchiveFolder, effectiveSelection),
        });
        items.push({
          id: "extract-sel-to",
          label: strings.browse.extractSelectedTo,
          onSelect: () => void handlePickAndExtractSelected(effectiveSelection),
        });
      }
    }

    if (items.length > 0) {
      openContextMenu(event, items, { density: "compact" });
    }
  };

  const previewRows = useMemo(() => selectableRows.filter((row) =>
    row.entryIndex !== null && !row.isDir && supportsPreview(row.name)), [selectableRows]);
  const previewRow = selectedPaths.size === 1 ? previewRows.find((row) => selectedPaths.has(row.key)) : undefined;
  const preview = previewRow && archive && mode === "archive" ? (
    <QuickLook key={archive.archivePath + ":" + previewRow.entryIndex + ":" + largePreview}
      name={previewRow.name} archivePath={archive.archivePath} index={previewRow.entryIndex!}
      size={previewRow.size} large={largePreview}
      manual={previewRow.size > 32 * 1024 ** 2 ||
        (!/^(zip|cbz)$/i.test(archive.format) && archive.totalBytes > 32 * 1024 ** 2)} />
  ) : null;

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    const tag = (event.target as HTMLElement | null)?.tagName;
    const inField = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
    if (largePreview && previewRow) {
      if (event.key === "Escape" || (!inField && event.key === " " && tag !== "BUTTON")) {
        event.preventDefault();
        setLargePreview(false);
      } else if (!inField && ["ArrowRight", "ArrowLeft", "ArrowUp", "ArrowDown"].includes(event.key)) {
        event.preventDefault();
        const delta = event.key === "ArrowRight" || event.key === "ArrowDown" ? 1 : -1;
        const next = previewRows[previewRows.indexOf(previewRow) + delta];
        if (next) setSelectedPaths(new Set([next.key]));
      }
      return;
    }
    if (preview && event.key === " " && !inField && tag !== "BUTTON") {
      event.preventDefault();
      setLargePreview(true);
      return;
    }
    if (event.altKey && event.key === "ArrowLeft") {
      event.preventDefault();
      navigateHistory(-1);
    } else if (event.altKey && event.key === "ArrowRight") {
      event.preventDefault();
      navigateHistory(1);
    } else if (event.key === "Backspace" && !inField) {
      event.preventDefault();
      handleUp();
    } else if (event.key === "Enter" && !inField && selectedPaths.size === 1) {
      const only = unifiedRows.find((r) => selectedPaths.has(r.key));
      if (only) {
        event.preventDefault();
        handleRowDoubleClick(only);
      }
    } else if (event.key === "Escape") {
      if (filterQuery) {
        event.preventDefault();
        setFilterQuery("");
      } else if (selectedPaths.size > 0) {
        event.preventDefault();
        setSelectedPaths(new Set());
      } else if (pendingOpenPw) {
        event.preventDefault();
        setPendingOpenPw(null);
      }
    }
  };

  const handleUnlockFileSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!archive || !pendingOpenPw || !openFilePassword) return;
    setUnlockingFile(true);
    try {
      const res = await onOpenEntry(
        archive.archivePath,
        pendingOpenPw.entryIndex,
        openFilePassword,
        openFileSavePw,
      );
      if (res.kind === "nestedArchive") {
        setPendingOpenPw(null);
        setOpenFilePassword("");
        const nextParents: NestedArchiveFrame[] = [
          ...parentFrames,
          {
            archivePath: archive.archivePath,
            name: archive.name,
            folder: archive.folder,
            returnDir: currentDir,
          },
        ];
        void loadArchive(res.path, undefined, undefined, false, true, "", nextParents);
      } else if (res.kind === "opened") {
        setPendingOpenPw(null);
        setOpenFilePassword("");
        if (res.unlocked && !archive.unlocked) {
          setArchive((prev) => (prev ? { ...prev, unlocked: true } : prev));
        }
      } else {
        setPendingOpenPw({ ...pendingOpenPw, wrongAttempt: true });
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : strings.browse.openErrorToast;
      onErrorToast(msg);
    } finally {
      setUnlockingFile(false);
    }
  };

  const handleChooseArchiveClick = async () => {
    const chosen = await onPickArchive();
    if (chosen) onChooseAnother(chosen);
  };

  const handleLockedSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!locked || !lockedPassword) return;
    void loadArchive(locked.archivePath, lockedPassword, lockedSavePw, true, true, "", parentFrames);
  };

  const breadcrumbs = useMemo(() => breadcrumbsFor(currentDir), [currentDir]);
  const folderBreadcrumbs = useMemo(() => {
    const p = mode === "archive" ? effectiveArchiveFolder : folderListing?.path ?? "";
    return splitWindowsPath(p);
  }, [effectiveArchiveFolder, folderListing, mode]);

  const pathBarRef = useRef<HTMLElement>(null);
  const [copiedPath, setCopiedPath] = useState("");
  const activeArchive = archive ?? locked;
  const realPath = mode === "folder" ? folderListing?.path
    : mode === "archive" && activeArchive ? parentFrames[0]?.archivePath ?? activeArchive.archivePath : undefined;
  const fullPath = mode === "archive" && activeArchive
    ? [
        realPath,
        ...parentFrames.flatMap((frame, index) => [
          frame.returnDir,
          parentFrames[index + 1]?.name ?? activeArchive.name,
        ]),
        currentDir,
      ].filter(Boolean).join("\\").replaceAll("/", "\\")
    : realPath;
  useEffect(() => {
    if (!copiedPath) return;
    const timer = window.setTimeout(() => setCopiedPath(""), 1500);
    return () => window.clearTimeout(timer);
  }, [copiedPath]);
  const copyPath = async (path: string) => {
    setCopiedPath("");
    try {
      await navigator.clipboard.writeText(path);
      setCopiedPath(path);
    } catch {
      onErrorToast(strings.browse.copyFailed);
    }
  };
  useLayoutEffect(() => {
    const bar = pathBarRef.current;
    if (!bar) return;
    const updateFade = () => {
      const left = bar.scrollLeft > 0;
      const right = bar.scrollLeft + bar.clientWidth < bar.scrollWidth - 1;
      bar.style.maskImage = left || right
        ? `linear-gradient(to right, ${left ? "transparent, black 16px" : "black"}, ${right ? "black calc(100% - 16px), transparent" : "black"})`
        : "";
    };
    const revealEnd = () => {
      bar.scrollLeft = Math.max(0, bar.scrollWidth - bar.clientWidth);
      updateFade();
    };
    const scrollPath = (event: WheelEvent) => {
      if (event.ctrlKey || !event.deltaY || bar.scrollWidth <= bar.clientWidth) return;
      event.preventDefault();
      const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? bar.clientWidth : 1;
      bar.scrollLeft += event.deltaY * unit;
      updateFade();
    };
    revealEnd();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(revealEnd);
    observer?.observe(bar);
    bar.addEventListener("scroll", updateFade);
    bar.addEventListener("wheel", scrollPath, { passive: false });
    return () => {
      observer?.disconnect();
      bar.removeEventListener("scroll", updateFade);
      bar.removeEventListener("wheel", scrollPath);
    };
  }, [folderBreadcrumbs, parentFrames, archive, locked, currentDir]);

  const canGoBack = historyIndex > 0;
  const canGoForward = historyIndex >= 0 && historyIndex < history.length - 1;
  const canGoUp =
    (mode === "archive" &&
      (Boolean(currentDir) || parentFrames.length > 0 || Boolean(effectiveArchiveFolder))) ||
    (mode === "folder" && Boolean(folderListing?.parent));

  const renderSortIcon = (key: SortKey) => {
    if (prefs.sortKey !== key) return null;
    return prefs.sortDir === "asc" ? (
      <ChevronUp className="size-3 shrink-0" />
    ) : (
      <ChevronDown className="size-3 shrink-0" />
    );
  };

  const listColumns = useMemo(
    () => computeListColumns(paneWidth, mode === "archive" ? "archive" : "folder"),
    [mode, paneWidth],
  );

  const renderListRow = (row: UnifiedRow) => {
    const isSelected = selectedPaths.has(row.key);
    const isOpening = row.entryIndex !== null && openingIndex === row.entryIndex;
    return (
      <li
        key={row.key}
        data-browse-item={row.key}
        onClick={(event) => handleRowClick(row, event)}
        onDoubleClick={() => handleRowDoubleClick(row)}
        onContextMenu={(event) => handleRowContextMenu(row, event)}
        style={{ gridTemplateColumns: listColumns.gridTemplateColumns }}
        className={`grid items-center gap-2 px-3 py-1.5 text-[13px] transition-colors select-none cursor-default ${
          isSelected ? "bg-active-fill" : "hover:bg-control"
        }`}
      >
        <label
          className={`inline-flex items-center justify-center ${
            row.isSymlink ? "cursor-not-allowed" : "cursor-pointer"
          }`}
          data-tooltip={row.isSymlink ? strings.browse.symlinkDisabled : undefined}
          onClick={(event) => event.stopPropagation()}
        >
          <input
            type="checkbox"
            aria-label={strings.browse.selectItem(row.name)}
            checked={isSelected}
            disabled={row.isSymlink}
            onChange={() => toggleRowCheckbox(row.key)}
            className="size-3.5 accent-[var(--color-accent-fill)] cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
          />
        </label>

        <div className="flex items-center gap-2 min-w-0">
          <EntryIcon
            name={row.name}
            isDir={row.isDir}
            isSymlink={row.isSymlink}
            isArchive={row.isArchive}
          />
          <span className="truncate text-fg" data-tooltip={row.path}>
            {row.name}
          </span>
          {row.parentHint && (
            <span className="truncate text-xs text-fg-muted">{row.parentHint}</span>
          )}
          {row.partsCount !== undefined && row.partsCount > 1 && (
            <span className="shrink-0 text-[11px] text-fg-muted tabular-nums">
              {strings.queue.partsCount(row.partsCount)}
            </span>
          )}
          {row.encrypted && archive && !archive.unlocked && !row.isDir && (
            <KeyRound className="size-3 shrink-0 text-warning" />
          )}
          {row.isSymlink && (
            <span className="shrink-0 rounded-[4px] bg-control px-1.5 py-0.5 text-[10px] font-medium text-fg-muted">
              {strings.browse.symlinkBadge}
            </span>
          )}
        </div>

        {listColumns.showType && (
          <span className="truncate text-xs text-fg-secondary">{row.typeLabel}</span>
        )}

        {listColumns.showSize && (
          <span className="text-right text-xs text-fg-muted tabular-nums whitespace-nowrap">
            {row.isDir
              ? mode === "archive"
                ? strings.browse.itemCount(row.fileCount)
                : "—"
              : formatBytes(row.size)}
          </span>
        )}

        {listColumns.showExtra &&
          (mode === "archive" ? (
            <span className="text-right text-xs text-fg-muted tabular-nums whitespace-nowrap">
              {row.packedSize !== null ? formatBytes(row.packedSize) : "—"}
            </span>
          ) : (
            <span className="text-right text-xs text-fg-muted tabular-nums whitespace-nowrap">
              {formatDateTime(row.modifiedMs)}
            </span>
          ))}

        {listColumns.showAction && (
          <div className="flex items-center justify-end">
            {mode === "archive" && !row.isDir && !row.isSymlink && row.archiveRow && (
              <button
                type="button"
                aria-label={`${row.isArchive ? strings.browse.browseContents : strings.browse.openFile}: ${row.name}`}
                data-tooltip={row.isArchive ? strings.browse.browseContents : strings.browse.openFile}
                disabled={isOpening}
                onClick={(event) => {
                  event.stopPropagation();
                  void handleOpenFile(row.archiveRow!);
                }}
                className="inline-flex size-6 items-center justify-center rounded-[5px] text-fg-muted hover:text-fg hover:bg-control-hover cursor-pointer disabled:cursor-wait"
              >
                {isOpening ? (
                  <Loader2 className="size-3.5 animate-spin" />
                ) : row.isArchive ? (
                  <FolderSearch className="size-3.5" />
                ) : (
                  <ExternalLink className="size-3.5" />
                )}
              </button>
            )}
          </div>
        )}
      </li>
    );
  };

  const tiles = prefs.viewMode === "tiles";
  const cardLayout = tiles
    ? "grid grid-cols-[repeat(auto-fill,minmax(min(100%,260px),1fr))] gap-1.5"
    : "grid grid-cols-[repeat(auto-fill,minmax(min(100%,124px),1fr))] gap-1.5";
  const renderGridCard = (row: UnifiedRow) => {
    const isSelected = selectedPaths.has(row.key);
    return (
      <div
        key={row.key}
        data-browse-item={row.key}
        onClick={(event) => handleRowClick(row, event)}
        onDoubleClick={() => handleRowDoubleClick(row)}
        onContextMenu={(event) => handleRowContextMenu(row, event)}
        className={`relative flex min-w-0 items-center gap-2 rounded-[10px] border select-none cursor-default transition-colors ${
          tiles ? "min-h-18 px-2 py-1.5" : "flex-col p-3 text-center"
        } ${
          isSelected
            ? "bg-active-fill border-line"
            : "border-transparent hover:bg-control"
        }`}
      >
        <input
          type="checkbox"
          aria-label={strings.browse.selectItem(row.name)}
          checked={isSelected}
          disabled={row.isSymlink}
          onClick={(event) => event.stopPropagation()}
          onChange={() => toggleRowCheckbox(row.key)}
          className={`size-3.5 shrink-0 accent-[var(--color-accent-fill)] cursor-pointer disabled:opacity-40 ${tiles ? "" : "absolute left-2 top-2"}`}
        />
        <EntryIcon
          name={row.name}
          isDir={row.isDir}
          isSymlink={row.isSymlink}
          isArchive={row.isArchive}
          className={tiles ? "size-8 shrink-0 text-fg-secondary" : "size-9 text-fg-secondary mt-2"}
        />
        <span className={tiles ? "min-w-0 flex-1" : "contents"}>
          <span className={tiles ? "line-clamp-2 text-[13px] leading-4 text-fg [overflow-wrap:anywhere]" : "w-full truncate text-xs text-fg"} data-tooltip={row.path}>
            {row.name}
          </span>
          <span className="block truncate text-[11px] text-fg-muted tabular-nums">
            {tiles && (!row.isDir || mode === "archive") && row.typeLabel + " · "}
            {row.isDir
              ? mode === "archive"
                ? strings.browse.itemCount(row.fileCount)
                : row.typeLabel
              : formatBytes(row.size)}
          </span>
        </span>
      </div>
    );
  };

  const placeHint =
    place === "smart"
      ? strings.staged.placeSmartHint
      : place === "archiveFolder"
        ? strings.staged.placeFolderHint
        : strings.staged.placeHereHint;

  const hasSelection = selectionSummary.selectedItems > 0;
  const hasSidebarContent = places.length > 0 || Boolean(archive);

  const renderMainContent = () => {
    if (mode === "empty" && !target && !loading && !folderLoading && !errorMessage && !locked) {
      return (
        <div className="flex flex-1 flex-col items-center justify-center px-6 py-16 text-center">
          <FolderSearch className="size-10 text-fg-muted mb-3" />
          <h1 className="text-[20px] font-semibold text-fg">{strings.browse.emptyTitle}</h1>
          <p className="mt-1.5 max-w-sm text-sm text-fg-secondary">{strings.browse.emptyBody}</p>
          <Button
            variant="primary"
            size="md"
            className="mt-5"
            onClick={() => void handleChooseArchiveClick()}
          >
            <FolderOpen className="size-4" />
            {strings.browse.chooseArchive}
          </Button>
        </div>
      );
    }

    if (loading || folderLoading) {
      return (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 px-6 py-16 text-center">
          <Loader2 className="size-6 animate-spin text-fg-secondary" />
          <p className="text-sm text-fg-secondary">{strings.browse.loading}</p>
        </div>
      );
    }

    if (errorMessage || folderError) {
      return (
        <div className="m-4 rounded-[12px] border border-danger-border bg-surface p-5 flex flex-col gap-3">
          <div className="flex items-start gap-2.5">
            <AlertCircle className="size-5 shrink-0 text-danger mt-0.5" />
            <div className="min-w-0">
              <h1 className="text-base font-semibold text-fg">{strings.browse.errorTitle}</h1>
              <p className="mt-1 text-sm text-fg-secondary break-words">
                {errorMessage ?? folderError}
              </p>
            </div>
          </div>
          <div className="flex items-center gap-2 pt-1">
            {(failedArchive || target) && mode === "archive" && (
              <Button
                variant="primary"
                size="md"
                onClick={() =>
                  void loadArchive(
                    failedArchive?.path ?? target!.path,
                    undefined,
                    undefined,
                    false,
                    true,
                    "",
                    failedArchive?.parentFrames ?? [],
                  )
                }
              >
                {strings.browse.tryAgain}
              </Button>
            )}
            <Button
              variant="secondary"
              size="md"
              onClick={() => void handleChooseArchiveClick()}
            >
              {strings.browse.chooseArchive}
            </Button>
          </div>
        </div>
      );
    }

    if (locked) {
      return (
        <div className="m-4 rounded-[12px] border border-warning-border bg-surface p-5 flex flex-col gap-4 max-w-xl">
          <div className="flex items-start gap-3 min-w-0">
            <Archive className="mt-0.5 size-5 shrink-0 text-fg-muted" />
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <h1
                  className="truncate text-base font-semibold text-fg"
                  data-tooltip={
                    isNested
                      ? [...parentFrames.map((f) => f.name), locked.name].join(" › ")
                      : locked.archivePath
                  }
                >
                  {locked.name}
                </h1>
                <span className="shrink-0 rounded-[4px] bg-active-fill px-1.5 py-0.5 text-[10px] font-medium text-fg-secondary">
                  {locked.format}
                </span>
              </div>
              <p className="mt-0.5 truncate text-xs text-fg-muted tabular-nums">
                {formatBytes(locked.sizeBytes)} · {effectiveArchiveFolder}
              </p>
            </div>
          </div>

          <form
            onSubmit={handleLockedSubmit}
            className="rounded-[8px] border border-warning-border bg-warning-fill p-4 flex flex-col gap-3"
          >
            <div>
              <p className="inline-flex items-center gap-1.5 text-sm font-semibold text-warning">
                <KeyRound className="size-4" />
                {strings.browse.lockedTitle}
              </p>
              <p className="mt-0.5 text-xs text-fg-secondary">
                {locked.wrongAttempt ? strings.browse.lockedWrong : strings.browse.lockedBody}
              </p>
            </div>
            <div className="flex items-center gap-2">
              <div className="relative flex-1">
                <input
                  type={lockedShowPw ? "text" : "password"}
                  value={lockedPassword}
                  onChange={(event) => setLockedPassword(event.target.value)}
                  placeholder={strings.password.placeholder}
                  autoFocus
                  className="h-8 w-full rounded-[8px] border border-line bg-control pl-2.5 pr-8 text-sm text-fg outline-none focus:border-progress-fill"
                />
                <button
                  type="button"
                  aria-label={lockedShowPw ? strings.password.hide : strings.password.show}
                  data-tooltip={lockedShowPw ? strings.password.hide : strings.password.show}
                  onClick={() => setLockedShowPw((prev) => !prev)}
                  className="absolute right-1 top-1 inline-flex size-6 items-center justify-center rounded-[4px] text-fg-muted hover:text-fg cursor-pointer"
                >
                  {lockedShowPw ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
                </button>
              </div>
              <Button
                type="submit"
                variant="primary"
                size="md"
                loading={unlocking}
                disabled={!lockedPassword}
              >
                {strings.password.unlock}
              </Button>
            </div>
            <label className="inline-flex items-center gap-2 text-xs text-fg-secondary cursor-pointer select-none w-fit">
              <input
                type="checkbox"
                checked={lockedSavePw}
                onChange={(event) => setLockedSavePw(event.target.checked)}
                className="size-3.5 accent-[var(--color-accent-fill)] cursor-pointer"
              />
              <span>{strings.password.saveForFuture}</span>
            </label>
          </form>
        </div>
      );
    }

    return (
      <div className="flex flex-1 min-h-0 flex-col">
        {/* Inline Extract All drawer when toggled inside an archive */}
        {mode === "archive" && archive && !missingPart && extractDrawerOpen && (
          <div className="border-b border-line bg-surface px-4 py-3 flex flex-col gap-3">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-col gap-1">
                <span className="text-xs font-medium text-fg-secondary">
                  {strings.staged.placeLabel}
                </span>
                <SegmentedControl
                  ariaLabel={strings.staged.placeLabel}
                  options={PLACE_OPTIONS}
                  value={place}
                  onChange={setPlace}
                />
              </div>

              <div className="flex flex-col gap-1 flex-1 min-w-[200px]">
                <span className="text-xs font-medium text-fg-secondary">
                  {strings.staged.outputLabel}
                </span>
                <div className="flex items-center gap-1.5">
                  <div
                    className="flex h-8 flex-1 min-w-0 items-center rounded-[8px] border border-line bg-control px-2.5 text-xs text-fg-secondary truncate"
                    data-tooltip={targetFolder ?? strings.staged.outputDefault}
                  >
                    <span className="truncate">
                      {targetFolder ?? strings.staged.outputDefault}
                    </span>
                  </div>
                  <Button
                    variant="secondary"
                    size="sm"
                    className="h-8"
                    onClick={async () => {
                      const chosen = await onPickFolder(targetFolder ?? effectiveArchiveFolder);
                      if (chosen) setTargetFolder(chosen);
                    }}
                  >
                    <FolderOpen className="size-3.5" />
                    {strings.staged.chooseFolder}
                  </Button>
                  {targetFolder && (
                    <button
                      type="button"
                      aria-label={strings.staged.resetFolder}
                      data-tooltip={strings.staged.resetFolder}
                      onClick={() => setTargetFolder(null)}
                      className="inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border border-line bg-control text-fg-muted hover:text-fg hover:bg-control-hover cursor-pointer"
                    >
                      <RotateCcw className="size-3.5" />
                    </button>
                  )}
                </div>
              </div>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className="flex flex-col gap-1">
                <p className="text-xs text-fg-muted">{placeHint}</p>
                {!isNested && (
                  <label className="flex items-center gap-2 cursor-pointer select-none">
                    <input
                      type="checkbox"
                      checked={deleteAfter}
                      onChange={(event) => setDeleteAfter(event.target.checked)}
                      className="size-4 accent-[var(--color-accent-fill)] cursor-pointer"
                    />
                    <span className="text-xs font-medium text-fg">
                      {strings.staged.deleteAfter}
                    </span>
                  </label>
                )}
              </div>
              <Button
                variant="primary"
                size="md"
                onClick={() => {
                  const effectiveDelete = isNested ? false : deleteAfter;
                  const effectiveDest = isNested
                    ? (targetFolder ?? effectiveArchiveFolder)
                    : targetFolder;
                  setExtractDrawerOpen(false);
                  void onExtractAll(archive.archivePath, place, effectiveDelete, effectiveDest);
                }}
              >
                {!isNested && deleteAfter ? strings.staged.extractAndDelete : strings.staged.extract}
              </Button>
            </div>
          </div>
        )}

        {/* Non-blocking warning banner for incomplete split archives */}
        {mode === "archive" && archive && missingPart && (
          <div
            role="status"
            className="mx-3 mt-3 mb-1 flex items-start gap-2.5 rounded-[10px] border border-warning-border bg-warning-fill px-3.5 py-2.5 text-xs"
          >
            <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" />
            <div className="min-w-0">
              <p className="font-semibold text-warning">
                {strings.browse.missingPartBannerTitle}
              </p>
              <p className="mt-0.5 text-fg-secondary break-words">
                {strings.browse.missingPartBannerBody(missingPart)}
              </p>
            </div>
          </div>
        )}

        {/* Inline password banner when opening an encrypted file inside a visible-header archive */}
        {pendingOpenPw && (
          <form
            onSubmit={(event) => void handleUnlockFileSubmit(event)}
            className="m-3 rounded-[10px] border border-warning-border bg-warning-fill p-3 flex flex-col gap-2"
          >
            <p className="inline-flex items-center gap-1.5 text-xs font-semibold text-warning">
              <KeyRound className="size-3.5" />
              {strings.browse.openFilePasswordTitle(pendingOpenPw.name)}
            </p>
            {pendingOpenPw.wrongAttempt && (
              <p className="text-xs text-warning">{strings.browse.openFilePasswordWrong}</p>
            )}
            <div className="flex items-center gap-2">
              <div className="relative flex-1">
                <input
                  type={openFileShowPw ? "text" : "password"}
                  value={openFilePassword}
                  onChange={(event) => setOpenFilePassword(event.target.value)}
                  placeholder={strings.password.placeholder}
                  autoFocus
                  className="h-8 w-full rounded-[8px] border border-line bg-control pl-2.5 pr-8 text-sm text-fg outline-none focus:border-progress-fill"
                />
                <button
                  type="button"
                  aria-label={openFileShowPw ? strings.password.hide : strings.password.show}
                  data-tooltip={openFileShowPw ? strings.password.hide : strings.password.show}
                  onClick={() => setOpenFileShowPw((prev) => !prev)}
                  className="absolute right-1 top-1 inline-flex size-6 items-center justify-center rounded-[4px] text-fg-muted hover:text-fg cursor-pointer"
                >
                  {openFileShowPw ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
                </button>
              </div>
              <Button
                type="submit"
                variant="secondary"
                size="sm"
                loading={unlockingFile}
                disabled={!openFilePassword}
                className="h-8"
              >
                {strings.password.unlock}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                className="h-8"
                onClick={() => {
                  setPendingOpenPw(null);
                  setOpenFilePassword("");
                }}
              >
                {strings.password.cancel}
              </Button>
            </div>
            <label className="inline-flex items-center gap-2 text-xs text-fg-secondary cursor-pointer select-none w-fit">
              <input
                type="checkbox"
                checked={openFileSavePw}
                onChange={(event) => setOpenFileSavePw(event.target.checked)}
                className="size-3.5 accent-[var(--color-accent-fill)] cursor-pointer"
              />
              <span>{strings.password.saveForFuture}</span>
            </label>
          </form>
        )}

        {/* List column headers */}
        {prefs.viewMode === "list" && (
          <div
            style={{ gridTemplateColumns: listColumns.gridTemplateColumns }}
            className="grid shrink-0 items-center gap-2 border-b border-line-soft bg-control px-3 py-1.5 text-xs font-medium text-fg-secondary select-none"
          >
            <label className="inline-flex items-center justify-center cursor-pointer">
              <input
                ref={selectAllRef}
                type="checkbox"
                aria-label={strings.browse.selectAll}
                checked={allVisibleSelected}
                disabled={selectableRows.length === 0}
                onChange={toggleSelectAllVisible}
                className="size-3.5 accent-[var(--color-accent-fill)] cursor-pointer disabled:cursor-not-allowed"
              />
            </label>
            <button
              type="button"
              onClick={() => handleSortClick("name")}
              className="flex min-w-0 items-center gap-1 text-left hover:text-fg cursor-pointer"
            >
              <span className="truncate">{strings.browse.colName}</span>
              {renderSortIcon("name")}
            </button>
            {listColumns.showType && (
              <button
                type="button"
                onClick={() => handleSortClick("type")}
                className="flex min-w-0 items-center gap-1 text-left hover:text-fg cursor-pointer"
              >
                <span className="truncate">{strings.browse.colType}</span>
                {renderSortIcon("type")}
              </button>
            )}
            {listColumns.showSize && (
              <button
                type="button"
                onClick={() => handleSortClick("size")}
                className="flex items-center justify-end gap-1 hover:text-fg cursor-pointer"
              >
                {renderSortIcon("size")}
                <span>{strings.browse.colSize}</span>
              </button>
            )}
            {listColumns.showExtra &&
              (mode === "archive" ? (
                <button
                  type="button"
                  onClick={() => handleSortClick("packed")}
                  className="flex items-center justify-end gap-1 hover:text-fg cursor-pointer"
                >
                  {renderSortIcon("packed")}
                  <span>{strings.browse.colPacked}</span>
                </button>
              ) : (
                <button
                  type="button"
                  onClick={() => handleSortClick("modified")}
                  className="flex items-center justify-end gap-1 hover:text-fg cursor-pointer"
                >
                  {renderSortIcon("modified")}
                  <span>{strings.browse.colModified}</span>
                </button>
              ))}
            {listColumns.showAction && <span />}
          </div>
        )}

        {/* Scrollable file area */}
        <div
          className="relative flex-1 min-h-0 overflow-y-auto select-none"
          onMouseDown={marquee.onMouseDown}
          onClickCapture={marquee.onClickCapture}
          onDoubleClick={(event) => {
            if (canGoUp && !(event.target as Element).closest("[data-browse-item], h2, button, input")) {
              handleUp();
            }
          }}
          onClick={() => {
            if (selectedPaths.size > 0) setSelectedPaths(new Set());
          }}
        >
          {marquee.box && (
            <div aria-hidden className="absolute z-10 pointer-events-none border border-accent bg-accent-fill/20" style={marquee.box} />
          )}
          {unifiedRows.length === 0 ? (
            <div className="px-4 py-12 text-center text-xs text-fg-muted">
              {filterQuery.trim()
                ? strings.browse.noMatches
                : mode === "folder"
                  ? strings.browse.folderEmpty
                  : strings.browse.emptyFolder}
            </div>
          ) : groupedRows ? (
            <div className="flex flex-col gap-3 p-2">
              {groupedRows.map((group) => (
                <section key={group.label} className="flex flex-col gap-1">
                  <h2 className="px-2 pt-1 text-[11px] font-semibold uppercase tracking-wide text-fg-muted">
                    {group.label} ({group.rows.length})
                  </h2>
                  {prefs.viewMode === "list" ? (
                    <ul className="divide-y divide-line-soft rounded-[8px] border border-line-soft overflow-hidden">
                      {group.rows.map(renderListRow)}
                    </ul>
                  ) : (
                    <div className={cardLayout}>
                      {group.rows.map(renderGridCard)}
                    </div>
                  )}
                </section>
              ))}
            </div>
          ) : prefs.viewMode === "list" ? (
            <ul className="divide-y divide-line-soft">{unifiedRows.map(renderListRow)}</ul>
          ) : (
            <div className={cardLayout + " p-2.5"}>
              {unifiedRows.map(renderGridCard)}
            </div>
          )}
        </div>
      </div>
    );
  };

  return (
    <div
      ref={containerRef}
      tabIndex={-1}
      onKeyDown={handleKeyDown}
      className="flex h-full min-h-0 flex-1 flex-col overflow-hidden outline-none"
    >
      {/* Unified Single-Row Explorer Toolbar */}
      {largePreview && preview && (
        <dialog ref={(dialog) => {
          if (dialog && !dialog.open) dialog.showModal();
        }} aria-label="Quick Look" onCancel={() => setLargePreview(false)}
          className="fui-floating m-auto w-[86vw] max-w-5xl rounded-xl border border-line bg-surface p-4 text-fg backdrop:bg-black/50">
          <div className="mb-3 flex items-center justify-between gap-3">
            <span className="truncate text-sm font-medium">{previewRow?.name}</span>
            <button type="button" aria-label="Close Preview" onClick={() => setLargePreview(false)}><X className="size-4" /></button>
          </div>
          {preview}
        </dialog>
      )}
      <div className="flex h-11 shrink-0 items-center gap-1.5 border-b border-line bg-surface px-2.5">
        {hasSidebarContent && (
          <button
            type="button"
            aria-label={strings.browse.sidebarToggle}
            data-tooltip={strings.browse.sidebarToggle}
            aria-pressed={prefs.sidebarOpen}
            onClick={() => updatePrefs({ sidebarOpen: !prefs.sidebarOpen })}
            className={`inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] cursor-pointer transition-colors ${
              prefs.sidebarOpen
                ? "bg-active-fill text-fg"
                : "text-fg-secondary hover:bg-control hover:text-fg"
            }`}
          >
            <PanelLeft className="size-4" />
          </button>
        )}

        <div className="flex items-center gap-0.5 shrink-0">
          <button
            type="button"
            aria-label={strings.browse.back}
            data-tooltip={strings.browse.back}
            disabled={!canGoBack}
            onClick={() => navigateHistory(-1)}
            className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-secondary hover:bg-control hover:text-fg disabled:opacity-35 disabled:cursor-not-allowed cursor-pointer"
          >
            <ArrowLeft className="size-4" />
          </button>
          <button
            type="button"
            aria-label={strings.browse.forward}
            data-tooltip={strings.browse.forward}
            disabled={!canGoForward}
            onClick={() => navigateHistory(1)}
            className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-secondary hover:bg-control hover:text-fg disabled:opacity-35 disabled:cursor-not-allowed cursor-pointer"
          >
            <ArrowRight className="size-4" />
          </button>
          <button
            type="button"
            aria-label={strings.browse.upOneLevel}
            data-tooltip={strings.browse.upOneLevel}
            disabled={!canGoUp}
            onClick={handleUp}
            className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-secondary hover:bg-control hover:text-fg disabled:opacity-35 disabled:cursor-not-allowed cursor-pointer"
          >
            <ArrowUp className="size-4" />
          </button>
        </div>

        {/* Clickable Breadcrumb Address Bar */}
        <nav
          aria-label="Browse Path"
          ref={pathBarRef}
          style={{ scrollbarWidth: "none", whiteSpace: "nowrap" }}
          className="flex h-7 flex-1 min-w-[140px] items-center gap-0.5 overflow-x-auto rounded-[6px] border border-line bg-control px-2 text-xs"
        >
          {folderBreadcrumbs.map((crumb, idx) => (
            <span key={crumb.path} className="inline-flex shrink-0 items-center gap-0.5">
              {idx > 0 && <ChevronRight className="size-3 text-fg-muted" />}
              <button
                type="button"
                onClick={() => void loadFolder(crumb.path)}
                data-tooltip={crumb.label}
                className={`rounded-[4px] px-1 py-0.5 cursor-pointer transition-colors ${
                  mode === "folder" && idx === folderBreadcrumbs.length - 1
                    ? "font-medium text-fg"
                    : "text-fg-secondary hover:text-fg hover:bg-control-hover"
                }`}
              >
                {crumb.label}
              </button>
            </span>
          ))}
          {mode === "archive" && (archive || locked) && (
            <>
              {parentFrames.map((frame, frameIdx) => {
                const frameCrumbs = breadcrumbsFor(frame.returnDir);
                return (
                  <span
                    key={`${frame.archivePath}-${frameIdx}`}
                    className="inline-flex shrink-0 items-center gap-0.5"
                  >
                    {(frameIdx > 0 || folderBreadcrumbs.length > 0) && (
                      <ChevronRight className="size-3 shrink-0 text-fg-muted" />
                    )}
                    <button
                      type="button"
                      data-tooltip={frame.name}
                      onClick={() =>
                        void loadArchive(
                          frame.archivePath,
                          undefined,
                          undefined,
                          false,
                          true,
                          "",
                          parentFrames.slice(0, frameIdx),
                        )
                      }
                      className="inline-flex shrink-0 items-center gap-1 rounded-[4px] px-1.5 py-0.5 text-accent hover:bg-control-hover cursor-pointer transition-colors"
                    >
                      <Archive className="size-3 shrink-0" />
                      <span>{frame.name}</span>
                    </button>
                    {frameCrumbs.map((crumb) => (
                      <span key={crumb.path} className="inline-flex shrink-0 items-center gap-0.5">
                        <ChevronRight className="size-3 text-fg-muted" />
                        <button
                          type="button"
                          data-tooltip={crumb.label}
                          onClick={() =>
                            void loadArchive(
                              frame.archivePath,
                              undefined,
                              undefined,
                              false,
                              true,
                              crumb.path,
                              parentFrames.slice(0, frameIdx),
                            )
                          }
                          className="rounded-[4px] px-1 py-0.5 text-fg-secondary hover:text-fg hover:bg-control-hover cursor-pointer transition-colors"
                        >
                          {crumb.label}
                        </button>
                      </span>
                    ))}
                  </span>
                );
              })}
              {(parentFrames.length > 0 || folderBreadcrumbs.length > 0) && (
                <ChevronRight className="size-3 shrink-0 text-fg-muted" />
              )}
              <button
                type="button"
                onClick={() => {
                  if (archive) navigateToDir("");
                }}
                data-tooltip={archive?.name ?? locked?.name}
                className={`inline-flex shrink-0 items-center gap-1 rounded-[4px] px-1.5 py-0.5 cursor-pointer transition-colors ${
                  breadcrumbs.length === 0
                    ? "font-medium text-fg bg-active-fill"
                    : "text-accent hover:bg-control-hover"
                }`}
              >
                <Archive className="size-3 shrink-0" />
                <span>{archive?.name ?? locked?.name}</span>
              </button>
              {archive &&
                breadcrumbs.map((crumb, idx) => (
                  <span key={crumb.path} className="inline-flex shrink-0 items-center gap-0.5">
                    <ChevronRight className="size-3 text-fg-muted" />
                    <button
                      type="button"
                      onClick={() => navigateToDir(crumb.path)}
                      data-tooltip={crumb.label}
                      className={`rounded-[4px] px-1 py-0.5 cursor-pointer transition-colors ${
                        idx === breadcrumbs.length - 1
                          ? "font-medium text-fg"
                          : "text-fg-secondary hover:text-fg hover:bg-control-hover"
                      }`}
                    >
                      {crumb.label}
                    </button>
                  </span>
                ))}
            </>
          )}
        </nav>
        <button
          type="button"
          className="inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] text-fg-secondary hover:bg-control hover:text-fg disabled:opacity-40"
          disabled={!realPath}
          aria-label={strings.browse.copyPath}
          data-tooltip={strings.browse.copyPath}
          onClick={() => realPath && void copyPath(realPath)}
          onContextMenu={(event) => {
            if (!realPath || !fullPath) return;
            event.preventDefault();
            openContextMenu(event, [
              { id: "real-path", label: strings.browse.copyRealPath, onSelect: () => void copyPath(realPath) },
              { id: "full-path", label: strings.browse.copyFullPath, onSelect: () => void copyPath(fullPath) },
            ], { density: "compact" });
          }}
        >
          {copiedPath && (copiedPath === realPath || copiedPath === fullPath)
            ? <Check className="size-4" /> : <Copy className="size-4" />}
        </button>

        {/* Inline Filter */}
        <div className="relative w-36 shrink-0 hidden sm:block">
          <Search className="pointer-events-none absolute left-2 top-1.5 size-3.5 text-fg-muted" />
          <input
            type="text"
            value={filterQuery}
            onChange={(event) => setFilterQuery(event.target.value)}
            placeholder={strings.browse.filterPlaceholder}
            aria-label={strings.browse.filterPlaceholder}
            className="h-7 w-full rounded-[6px] border border-line bg-control pl-7 pr-6 text-xs text-fg placeholder:text-fg-muted outline-none focus:border-progress-fill"
          />
          {filterQuery && (
            <button
              type="button"
              aria-label={strings.browse.clearFilter}
              data-tooltip={strings.browse.clearFilter}
              onClick={() => setFilterQuery("")}
              className="absolute right-1 top-1 inline-flex size-5 items-center justify-center rounded-[4px] text-fg-muted hover:text-fg cursor-pointer"
            >
              <X className="size-3" />
            </button>
          )}
        </div>

        <button
          type="button"
          aria-label={strings.browse.sortBy}
          data-tooltip={strings.browse.sortBy}
          aria-haspopup="menu"
          className="inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] text-fg-secondary hover:bg-control hover:text-fg cursor-pointer"
          onClick={(event) => {
            const columns: [SortKey, string][] = [
              ["name", strings.browse.colName], ["type", strings.browse.colType],
              ["size", strings.browse.colSize],
              mode === "archive" ? ["packed", strings.browse.colPacked] : ["modified", strings.browse.colModified],
            ];
            openContextMenu(event, columns.map(([key, label]) => ({
              id: key, label, icon: renderSortIcon(key), onSelect: () => handleSortClick(key),
            })), { density: "compact" });
          }}
        >
          <ArrowUpDown className="size-4" />
        </button>
        <button
          type="button"
          aria-label={strings.browse.groupByType}
          data-tooltip={strings.browse.groupByType}
          aria-pressed={prefs.groupByType}
          onClick={() => updatePrefs({ groupByType: !prefs.groupByType })}
          className={`inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] cursor-pointer transition-colors ${
            prefs.groupByType
              ? "bg-active-fill text-fg"
              : "text-fg-secondary hover:bg-control hover:text-fg"
          }`}
        >
          <Layers className="size-4" />
        </button>
        <button
          type="button"
          aria-label={strings.browse.archivesFirst}
          data-tooltip={strings.browse.archivesFirst}
          aria-pressed={prefs.archivesFirst}
          onClick={() => updatePrefs({ archivesFirst: !prefs.archivesFirst })}
          className={`inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] cursor-pointer transition-colors ${
            prefs.archivesFirst
              ? "bg-active-fill text-fg"
              : "text-fg-secondary hover:bg-control hover:text-fg"
          }`}
        >
          <Archive className="size-4" />
        </button>

        <div className="inline-flex shrink-0 items-center rounded-[6px] border border-line bg-control p-0.5">
          <button
            type="button"
            aria-label={strings.browse.viewList}
            data-tooltip={strings.browse.viewList}
            aria-pressed={prefs.viewMode === "list"}
            onClick={() => updatePrefs({ viewMode: "list" })}
            className={`inline-flex size-6 items-center justify-center rounded-[4px] cursor-pointer ${
              prefs.viewMode === "list" ? "bg-active-fill text-fg" : "text-fg-muted hover:text-fg"
            }`}
          >
            <List className="size-3.5" />
          </button>
          <button
            type="button"
            aria-label={strings.browse.viewTiles}
            data-tooltip={strings.browse.viewTiles}
            aria-pressed={tiles}
            onClick={() => updatePrefs({ viewMode: "tiles" })}
            className={`inline-flex size-6 items-center justify-center rounded-[4px] cursor-pointer ${
              tiles ? "bg-active-fill text-fg" : "text-fg-muted hover:text-fg"
            }`}
          >
            <PanelsTopLeft className="size-3.5" />
          </button>
          <button
            type="button"
            aria-label={strings.browse.viewGrid}
            data-tooltip={strings.browse.viewGrid}
            aria-pressed={prefs.viewMode === "grid"}
            onClick={() => updatePrefs({ viewMode: "grid" })}
            className={`inline-flex size-6 items-center justify-center rounded-[4px] cursor-pointer ${
              prefs.viewMode === "grid" ? "bg-active-fill text-fg" : "text-fg-muted hover:text-fg"
            }`}
          >
            <LayoutGrid className="size-3.5" />
          </button>
        </div>

        <button
          type="button"
          aria-label={strings.browse.detailsToggle}
          data-tooltip={strings.browse.detailsToggle}
          aria-pressed={prefs.detailsOpen}
          onClick={() => updatePrefs({ detailsOpen: !prefs.detailsOpen })}
          className={`inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] cursor-pointer transition-colors ${
            prefs.detailsOpen
              ? "bg-active-fill text-fg"
              : "text-fg-secondary hover:bg-control hover:text-fg"
          }`}
        >
          <PanelRight className="size-4" />
        </button>

        <button
          type="button"
          aria-label={strings.browse.openAnother}
          data-tooltip={strings.browse.openAnother}
          onClick={() => void handleChooseArchiveClick()}
          className="inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] text-fg-secondary hover:bg-control hover:text-fg cursor-pointer"
        >
          <FolderOpen className="size-4" />
        </button>

        {mode === "archive" && archive && onTestArchives && (
          <button type="button" aria-label={strings.browse.testArchive} data-tooltip={strings.browse.testArchive}
            className="inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] hover:bg-control-hover cursor-pointer"
            onClick={() => onTestArchives([archive.archivePath])}>
            <ShieldCheck className="size-4" />
          </button>
        )}
        {mode === "archive" && archive && (
          <span
            className="inline-flex shrink-0"
            data-tooltip={
              missingPart ? strings.browse.extractAllDisabledMissingPart(missingPart) : undefined
            }
          >
            <Button
              variant={!hasSelection && !extractDrawerOpen && !missingPart ? "primary" : "secondary"}
              size="sm"
              disabled={Boolean(missingPart)}
              aria-pressed={!missingPart && extractDrawerOpen}
              className={
                !missingPart && extractDrawerOpen
                  ? "!bg-active-fill !text-fg !border-progress-fill h-7"
                  : "h-7"
              }
              onClick={() => setExtractDrawerOpen((prev) => !prev)}
            >
              {strings.browse.extractAll}
            </Button>
          </span>
        )}
      </div>

      {/* Main Split Area: Left Dual-Tree Sidebar + Center File View + Right Details Inspector */}
      <div className="flex flex-1 min-h-0 overflow-hidden">
        {hasSidebarContent && prefs.sidebarOpen && (
          <BrowseSidebar
            width={prefs.sidebarWidth}
            onWidthChange={(w) => updatePrefs({ sidebarWidth: w })}
            places={places}
            activeFolder={mode === "folder" ? folderListing?.path ?? null : effectiveArchiveFolder || null}
            activeArchivePath={
              archive
                ? isNested
                  ? [...parentFrames.map((f) => f.name), archive.name].join(" › ")
                  : archive.archivePath
                : null
            }
            activeArchiveName={archive?.name ?? null}
            activeArchiveDir={currentDir}
            archiveFolderTree={archiveFolderTree}
            onSelectFolder={(path) => void loadFolder(path)}
            onOpenArchive={(path) => void loadArchive(path)}
            onSelectArchiveDir={(dir) => navigateToDir(dir)}
            onLoadDirectory={onListDirectory}
          />
        )}

        <div
          ref={centerPaneRef}
          className="flex flex-1 min-w-0 min-h-0 flex-col bg-page overflow-hidden"
        >
          {renderMainContent()}
        </div>

        {prefs.detailsOpen && (
          <BrowseDetailsPane
            preview={!largePreview && preview}
            selectedItem={activeDetailsItem}
            selectionCount={selectedPaths.size}
            selectionSummaryLabel={
              mode === "archive" && hasSelection
                ? strings.browse.selectionSummary(
                    selectionSummary.selectedItems,
                    selectionSummary.fileCount,
                    formatBytes(selectionSummary.totalBytes),
                  )
                : null
            }
            archive={mode === "archive" ? archive : null}
            inFolderMode={mode === "folder"}
            onOpenSelected={
              activeDetailsItem && mode === "archive"
                ? () => {
                    const row = unifiedRows.find((r) => r.key === activeDetailsItem.path);
                    if (row?.archiveRow) void handleOpenFile(row.archiveRow);
                  }
                : undefined
            }
            onExtractSelectedFolderArchive={
              onExtractFolderArchives && selectedFolderArchives.length > 0
                ? (extractPlace) => onExtractFolderArchives(selectedFolderArchives, extractPlace, false)
                : undefined
            }
            onRevealInExplorer={
              onRevealInExplorer ? (path) => void onRevealInExplorer(path) : undefined
            }
          />
        )}
      </div>

      {/* Quiet 28 px Status Bar + Contextual Selection Actions */}
      <div className="flex min-h-[28px] shrink-0 flex-wrap items-center justify-between gap-2 border-t border-line bg-surface px-3 py-1 text-xs text-fg-muted">
        <div className="flex items-center gap-2 tabular-nums">
          <span>{strings.browse.itemCount(unifiedRows.length)}</span>
          {hasSelection && (
            <>
              <span>·</span>
              <span className="text-fg-secondary">
                {mode === "archive"
                  ? strings.browse.selectionSummary(
                      selectionSummary.selectedItems,
                      selectionSummary.fileCount,
                      formatBytes(selectionSummary.totalBytes),
                    )
                  : `${selectionSummary.selectedItems} selected`}
              </span>
            </>
          )}
          {mode === "archive" && archive && (
            <>
              <span>·</span>
              <span>
                {archive.format} · {strings.browse.fileCount(archive.totalFiles)} ·{" "}
                {formatBytes(archive.totalBytes)}
              </span>
              {archive.hasEncrypted && !archive.unlocked && (
                <span className="inline-flex items-center gap-1 rounded-[4px] bg-warning-fill border border-warning-border px-1.5 py-0 text-[10px] font-medium text-warning">
                  <KeyRound className="size-2.5" />
                  {strings.browse.encryptedBadge}
                </span>
              )}
            </>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          {mode === "archive" && archive && hasSelection && (
            <>
              <Button
                variant="secondary"
                size="sm"
                className="h-6 text-[11px]"
                loading={extractingSelected}
                onClick={() => void handleExtractSelectedTo(effectiveArchiveFolder)}
              >
                {strings.browse.extractSelectedHere}
              </Button>
              <Button
                variant={extractDrawerOpen ? "secondary" : "primary"}
                size="sm"
                className="h-6 text-[11px]"
                loading={extractingSelected}
                onClick={() => void handlePickAndExtractSelected()}
              >
                {strings.browse.extractSelectedTo}
              </Button>
            </>
          )}
          {mode === "folder" && onExtractFolderArchives && selectedFolderArchives.length > 0 && (
            <>
              <Button
                variant="primary"
                size="sm"
                className="h-6 text-[11px]"
                onClick={() => onExtractFolderArchives(selectedFolderArchives, "smart", false)}
              >
                {strings.browse.extractSmart}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                className="h-6 text-[11px]"
                onClick={() =>
                  onExtractFolderArchives(selectedFolderArchives, "archiveFolder", false)
                }
              >
                {strings.browse.extractToFolder}
              </Button>
              <Button
                variant="secondary"
                size="sm"
                className="h-6 text-[11px]"
                onClick={() => onExtractFolderArchives(selectedFolderArchives, "inPlace", false)}
              >
                {strings.browse.extractHere}
              </Button>
            </>
          )}
        </div>
      </div>
    </div>
  );
}
