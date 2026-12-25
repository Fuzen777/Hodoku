import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import {
  AlertCircle,
  Archive,
  ArrowUp,
  ChevronRight,
  ExternalLink,
  Eye,
  EyeOff,
  File,
  FileArchive,
  FileAudio,
  FileCode,
  FileImage,
  FileText,
  FileVideo,
  Folder,
  FolderOpen,
  FolderSearch,
  KeyRound,
  Link2,
  Loader2,
  RotateCcw,
  Search,
  X,
} from "lucide-react";
import {
  breadcrumbsFor,
  buildBrowserRows,
  computeSelectionSummary,
  parentDirOf,
  type BrowserRow,
} from "../browseTree";
import { formatBytes } from "../format";
import { strings } from "../strings";
import type {
  BrowseArchiveInfo,
  BrowseArchiveResponse,
  OpenEntryResponse,
  UnpackPlace,
} from "../types";
import { Button } from "./Button";
import { SegmentedControl } from "./SegmentedControl";

export interface BrowseTarget {
  path: string;
  seq: number;
}

export interface ArchiveBrowserProps {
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

const PLACE_OPTIONS = [
  { value: "smart" as const, label: strings.staged.placeSmart, tooltip: strings.staged.placeSmartHint },
  { value: "archiveFolder" as const, label: strings.staged.placeFolder, tooltip: strings.staged.placeFolderHint },
  { value: "inPlace" as const, label: strings.staged.placeHere, tooltip: strings.staged.placeHereHint },
];

const ARCHIVE_EXTS = new Set(["zip", "cbz", "rar", "cbr", "7z", "tar", "gz", "bz2", "xz", "zst", "iso", "cab"]);
const IMAGE_EXTS = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg", "ico", "avif", "tiff"]);
const AUDIO_EXTS = new Set(["mp3", "flac", "wav", "ogg", "opus", "m4a", "aac", "wma"]);
const VIDEO_EXTS = new Set(["mp4", "mkv", "avi", "mov", "webm", "wmv", "m4v"]);
const TEXT_EXTS = new Set(["txt", "md", "log", "pdf", "doc", "docx", "rtf", "csv", "ini", "cfg", "toml"]);
const CODE_EXTS = new Set(["rs", "ts", "tsx", "js", "jsx", "json", "yaml", "yml", "html", "css", "py", "ps1", "sh", "xml", "sql", "c", "cpp", "h", "go"]);

function FileIcon({ name }: { name: string }) {
  const dot = name.lastIndexOf(".");
  const ext = dot === -1 ? "" : name.slice(dot + 1).toLowerCase();
  if (ARCHIVE_EXTS.has(ext)) return <FileArchive className="size-4 shrink-0 text-fg-muted" />;
  if (IMAGE_EXTS.has(ext)) return <FileImage className="size-4 shrink-0 text-fg-muted" />;
  if (AUDIO_EXTS.has(ext)) return <FileAudio className="size-4 shrink-0 text-fg-muted" />;
  if (VIDEO_EXTS.has(ext)) return <FileVideo className="size-4 shrink-0 text-fg-muted" />;
  if (CODE_EXTS.has(ext)) return <FileCode className="size-4 shrink-0 text-fg-muted" />;
  if (TEXT_EXTS.has(ext)) return <FileText className="size-4 shrink-0 text-fg-muted" />;
  return <File className="size-4 shrink-0 text-fg-muted" />;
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
}: ArchiveBrowserProps) {
  const [loading, setLoading] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [archive, setArchive] = useState<BrowseArchiveInfo | null>(null);
  const [locked, setLocked] = useState<LockedState | null>(null);

  const [currentDir, setCurrentDir] = useState("");
  const [filterQuery, setFilterQuery] = useState("");
  const [selectedPaths, setSelectedPaths] = useState<Set<string>>(() => new Set());
  const [openingIndex, setOpeningIndex] = useState<number | null>(null);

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
  const selectAllRef = useRef<HTMLInputElement | null>(null);
  const containerRef = useRef<HTMLDivElement | null>(null);

  const loadArchive = useCallback(
    async (path: string, password?: string, saveForFuture?: boolean, isUnlock = false) => {
      const seq = (requestSeqRef.current += 1);
      if (isUnlock) {
        setUnlocking(true);
      } else {
        setLoading(true);
        setErrorMessage(null);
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
          setCurrentDir("");
          setFilterQuery("");
          setSelectedPaths(new Set());
          setTargetFolder(null);
          setPlace(defaultPlace);
          setDeleteAfter(defaultDelete);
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
        setErrorMessage(message);
      } finally {
        if (requestSeqRef.current === seq) {
          setLoading(false);
          setUnlocking(false);
        }
      }
    },
    [defaultDelete, defaultPlace, onBrowseArchive],
  );

  useEffect(() => {
    if (!target) return;
    const timer = window.setTimeout(() => {
      void loadArchive(target.path);
    }, 0);
    return () => window.clearTimeout(timer);
  }, [target, loadArchive]);

  const rows = useMemo(() => {
    if (!archive) return [];
    return buildBrowserRows(archive.entries, currentDir, filterQuery);
  }, [archive, currentDir, filterQuery]);

  const selectableRows = useMemo(
    () => rows.filter((row) => !row.isSymlink),
    [rows],
  );

  const selectionSummary = useMemo(() => {
    if (!archive) return { selectedItems: 0, fileCount: 0, totalBytes: 0 };
    return computeSelectionSummary(archive.entries, selectedPaths);
  }, [archive, selectedPaths]);

  const breadcrumbs = useMemo(() => breadcrumbsFor(currentDir), [currentDir]);

  const allVisibleSelected =
    selectableRows.length > 0 &&
    selectableRows.every((row) => selectedPaths.has(row.path));
  const someVisibleSelected =
    !allVisibleSelected && selectableRows.some((row) => selectedPaths.has(row.path));

  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate = someVisibleSelected;
    }
  }, [someVisibleSelected]);

  const navigateToDir = useCallback((nextDir: string) => {
    setCurrentDir(nextDir);
    setFilterQuery("");
    setSelectedPaths(new Set());
  }, []);

  const handleKeyDown = (event: React.KeyboardEvent<HTMLDivElement>) => {
    const tag = (event.target as HTMLElement | null)?.tagName;
    const inField = tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT";
    if (event.key === "Backspace" && !inField && currentDir) {
      event.preventDefault();
      navigateToDir(parentDirOf(currentDir));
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

  const toggleRowSelection = (path: string) => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (next.has(path)) {
        next.delete(path);
      } else {
        next.add(path);
      }
      return next;
    });
  };

  const toggleSelectAllVisible = () => {
    setSelectedPaths((prev) => {
      const next = new Set(prev);
      if (allVisibleSelected) {
        for (const row of selectableRows) {
          next.delete(row.path);
        }
      } else {
        for (const row of selectableRows) {
          next.add(row.path);
        }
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
      const res = await onOpenEntry(
        archive.archivePath,
        row.entryIndex,
        password,
        saveForFuture,
      );
      if (res.kind === "opened") {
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
      if (res.kind === "opened") {
        setPendingOpenPw(null);
        setOpenFilePassword("");
        if (res.unlocked && !archive.unlocked) {
          setArchive((prev) => (prev ? { ...prev, unlocked: true } : prev));
        }
      } else {
        setPendingOpenPw({
          ...pendingOpenPw,
          wrongAttempt: true,
        });
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : strings.browse.openErrorToast;
      onErrorToast(msg);
    } finally {
      setUnlockingFile(false);
    }
  };

  const handleExtractSelectedTo = async (destination: string) => {
    if (!archive || selectedPaths.size === 0) return;
    setExtractingSelected(true);
    try {
      await onExtractSelected(
        archive.archivePath,
        Array.from(selectedPaths),
        currentDir || null,
        destination,
      );
      setSelectedPaths(new Set());
    } catch (err) {
      const msg = err instanceof Error ? err.message : strings.browse.extractErrorToast;
      onErrorToast(msg);
    } finally {
      setExtractingSelected(false);
    }
  };

  const handlePickAndExtractSelected = async () => {
    if (!archive || selectedPaths.size === 0) return;
    const chosen = await onPickFolder(archive.folder);
    if (!chosen) return;
    await handleExtractSelectedTo(chosen);
  };

  const handleChooseArchiveClick = async () => {
    const chosen = await onPickArchive();
    if (chosen) onChooseAnother(chosen);
  };

  const handleLockedSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!locked || !lockedPassword) return;
    void loadArchive(locked.archivePath, lockedPassword, lockedSavePw, true);
  };

  if (!target && !archive && !locked && !loading && !errorMessage) {
    return (
      <div className="flex flex-col items-center justify-center rounded-[12px] border border-dashed border-line bg-surface px-6 py-16 text-center mt-6">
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

  if (loading) {
    return (
      <div className="flex flex-col items-center justify-center rounded-[12px] border border-line bg-surface px-6 py-16 text-center mt-6 gap-3">
        <Loader2 className="size-6 animate-spin text-fg-secondary" />
        <p className="text-sm text-fg-secondary">{strings.browse.loading}</p>
      </div>
    );
  }

  if (errorMessage) {
    return (
      <div className="rounded-[12px] border border-danger-border bg-surface p-6 mt-4 flex flex-col gap-3">
        <div className="flex items-start gap-2.5">
          <AlertCircle className="size-5 shrink-0 text-danger mt-0.5" />
          <div className="min-w-0">
            <h1 className="text-base font-semibold text-fg">{strings.browse.errorTitle}</h1>
            <p className="mt-1 text-sm text-fg-secondary break-words">{errorMessage}</p>
          </div>
        </div>
        <div className="flex items-center gap-2 pt-1">
          {target && (
            <Button variant="primary" size="md" onClick={() => void loadArchive(target.path)}>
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
      <section className="rounded-[12px] border border-warning-border bg-surface p-5 flex flex-col gap-4">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-start gap-3 min-w-0">
            <Archive className="mt-0.5 size-5 shrink-0 text-fg-muted" />
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <h1
                  className="truncate text-base font-semibold text-fg"
                  data-tooltip={locked.archivePath}
                >
                  {locked.name}
                </h1>
                <span className="shrink-0 rounded-[4px] bg-active-fill px-1.5 py-0.5 text-[10px] font-medium text-fg-secondary">
                  {locked.format}
                </span>
                {locked.partsCount > 1 && (
                  <span className="shrink-0 text-[11px] text-fg-muted tabular-nums">
                    {strings.queue.partsCount(locked.partsCount)}
                  </span>
                )}
              </div>
              <p className="mt-0.5 truncate text-xs text-fg-muted tabular-nums">
                {formatBytes(locked.sizeBytes)} · {locked.folder}
              </p>
            </div>
          </div>
          <button
            type="button"
            aria-label={strings.browse.openAnother}
            data-tooltip={strings.browse.openAnother}
            onClick={() => void handleChooseArchiveClick()}
            className="inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border border-line bg-control text-fg-secondary hover:text-fg hover:bg-control-hover cursor-pointer"
          >
            <FolderOpen className="size-4" />
          </button>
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
      </section>
    );
  }

  if (!archive) return null;

  const hasSelection = selectionSummary.selectedItems > 0;
  const extractAllIsPrimary = !hasSelection && !extractDrawerOpen;
  const placeHint =
    place === "smart"
      ? strings.staged.placeSmartHint
      : place === "archiveFolder"
        ? strings.staged.placeFolderHint
        : strings.staged.placeHereHint;

  return (
    <div
      ref={containerRef}
      tabIndex={-1}
      onKeyDown={handleKeyDown}
      className="flex flex-col gap-3 outline-none"
    >
      {/* Header Card */}
      <section className="rounded-[12px] border border-line bg-surface p-3.5 flex flex-col gap-3">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-start gap-2.5 min-w-0 flex-1">
            <Archive className="mt-0.5 size-5 shrink-0 text-fg-muted" />
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-1.5 min-w-0">
                <h1
                  className="truncate text-sm font-semibold text-fg"
                  data-tooltip={archive.archivePath}
                >
                  {archive.name}
                </h1>
                <span className="shrink-0 rounded-[4px] bg-control px-1.5 py-0.5 text-[10px] font-medium text-fg-secondary">
                  {archive.format}
                </span>
                {archive.partsCount > 1 && (
                  <span className="shrink-0 text-[11px] text-fg-muted tabular-nums">
                    {strings.queue.partsCount(archive.partsCount)}
                  </span>
                )}
                {archive.hasEncrypted && !archive.unlocked && (
                  <span className="inline-flex shrink-0 items-center gap-1 rounded-[4px] bg-warning-fill border border-warning-border px-1.5 py-0.5 text-[10px] font-medium text-warning">
                    <KeyRound className="size-3" />
                    {strings.browse.encryptedBadge}
                  </span>
                )}
              </div>
              <p className="mt-0.5 truncate text-xs text-fg-muted tabular-nums">
                {strings.browse.fileCount(archive.totalFiles)} · {formatBytes(archive.totalBytes)} ·{" "}
                {archive.folder}
              </p>
            </div>
          </div>

          <div className="flex items-center gap-1.5 shrink-0">
            <button
              type="button"
              aria-label={strings.browse.openAnother}
              data-tooltip={strings.browse.openAnother}
              onClick={() => void handleChooseArchiveClick()}
              className="inline-flex size-8 items-center justify-center rounded-[8px] border border-line bg-control text-fg-secondary hover:text-fg hover:bg-control-hover cursor-pointer"
            >
              <FolderOpen className="size-4" />
            </button>
            <Button
              variant={extractAllIsPrimary ? "primary" : "secondary"}
              size="md"
              aria-pressed={extractDrawerOpen}
              className={
                extractDrawerOpen
                  ? "!bg-active-fill !text-fg !border-progress-fill"
                  : ""
              }
              onClick={() => setExtractDrawerOpen((prev) => !prev)}
            >
              {strings.browse.extractAll}
            </Button>
          </div>
        </div>

        {/* Inline Extract All Drawer */}
        {extractDrawerOpen && (
          <div className="flex flex-col gap-3 border-t border-line-soft pt-3">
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
                      const chosen = await onPickFolder(targetFolder ?? archive.folder);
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

            <p className="text-xs text-fg-muted">{placeHint}</p>

            <div className="flex flex-wrap items-center justify-between gap-3 pt-0.5">
              <label className="flex items-start gap-2 cursor-pointer select-none">
                <input
                  type="checkbox"
                  checked={deleteAfter}
                  onChange={(event) => setDeleteAfter(event.target.checked)}
                  className="mt-0.5 size-4 accent-[var(--color-accent-fill)] cursor-pointer"
                />
                <span className="flex flex-col">
                  <span className="text-sm font-medium text-fg">
                    {strings.staged.deleteAfter}
                  </span>
                  <span className="text-xs text-fg-muted">
                    {strings.staged.deleteAfterHint}
                  </span>
                </span>
              </label>

              <Button
                variant="primary"
                size="md"
                onClick={() => {
                  setExtractDrawerOpen(false);
                  void onExtractAll(archive.archivePath, place, deleteAfter, targetFolder);
                }}
              >
                {deleteAfter ? strings.staged.extractAndDelete : strings.staged.extract}
              </Button>
            </div>
          </div>
        )}
      </section>

      {/* Inline password banner when opening an encrypted file inside a visible-header archive */}
      {pendingOpenPw && (
        <form
          onSubmit={(event) => void handleUnlockFileSubmit(event)}
          className="rounded-[12px] border border-warning-border bg-warning-fill p-3.5 flex flex-col gap-2.5"
        >
          <div className="flex items-start justify-between gap-2">
            <div>
              <p className="inline-flex items-center gap-1.5 text-xs font-semibold text-warning">
                <KeyRound className="size-3.5" />
                {strings.browse.openFilePasswordTitle(pendingOpenPw.name)}
              </p>
              {pendingOpenPw.wrongAttempt && (
                <p className="mt-0.5 text-xs text-warning">
                  {strings.browse.openFilePasswordWrong}
                </p>
              )}
            </div>
          </div>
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

      {/* Navigation & Filter Toolbar */}
      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          aria-label={strings.browse.upOneLevel}
          data-tooltip={strings.browse.upOneLevel}
          disabled={!currentDir}
          onClick={() => navigateToDir(parentDirOf(currentDir))}
          className="inline-flex size-8 shrink-0 items-center justify-center rounded-[8px] border border-line bg-control text-fg-secondary hover:text-fg hover:bg-control-hover disabled:opacity-40 disabled:cursor-not-allowed cursor-pointer"
        >
          <ArrowUp className="size-4" />
        </button>

        <nav
          aria-label="Archive Path"
          className="flex h-8 flex-1 min-w-[180px] items-center gap-0.5 overflow-x-auto rounded-[8px] border border-line bg-control px-2 text-xs"
        >
          <button
            type="button"
            onClick={() => navigateToDir("")}
            className={`shrink-0 rounded-[4px] px-1.5 py-0.5 cursor-pointer transition-colors ${
              breadcrumbs.length === 0
                ? "font-medium text-fg"
                : "text-fg-secondary hover:text-fg hover:bg-control-hover"
            }`}
          >
            {archive.name}
          </button>
          {breadcrumbs.map((crumb, idx) => (
            <span key={crumb.path} className="inline-flex shrink-0 items-center gap-0.5">
              <ChevronRight className="size-3.5 text-fg-muted" />
              <button
                type="button"
                onClick={() => navigateToDir(crumb.path)}
                className={`rounded-[4px] px-1.5 py-0.5 cursor-pointer transition-colors ${
                  idx === breadcrumbs.length - 1
                    ? "font-medium text-fg"
                    : "text-fg-secondary hover:text-fg hover:bg-control-hover"
                }`}
              >
                {crumb.label}
              </button>
            </span>
          ))}
        </nav>

        <div className="relative w-44 shrink-0">
          <Search className="pointer-events-none absolute left-2.5 top-2 size-3.5 text-fg-muted" />
          <input
            type="text"
            value={filterQuery}
            onChange={(event) => setFilterQuery(event.target.value)}
            placeholder={strings.browse.filterPlaceholder}
            aria-label={strings.browse.filterPlaceholder}
            className="h-8 w-full rounded-[8px] border border-line bg-control pl-8 pr-7 text-xs text-fg placeholder:text-fg-muted outline-none focus:border-progress-fill"
          />
          {filterQuery && (
            <button
              type="button"
              aria-label={strings.browse.clearFilter}
              data-tooltip={strings.browse.clearFilter}
              onClick={() => setFilterQuery("")}
              className="absolute right-1.5 top-1.5 inline-flex size-5 items-center justify-center rounded-[4px] text-fg-muted hover:text-fg cursor-pointer"
            >
              <X className="size-3" />
            </button>
          )}
        </div>
      </div>

      {/* File List Card */}
      <section className="rounded-[12px] border border-line bg-surface overflow-hidden">
        <div className="grid grid-cols-[28px_minmax(0,1fr)_96px_32px] items-center gap-2 border-b border-line-soft bg-control px-3 py-2 text-xs font-medium text-fg-secondary">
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
          <span>{strings.browse.colName}</span>
          <span className="text-right">{strings.browse.colSize}</span>
          <span />
        </div>

        {rows.length === 0 ? (
          <div className="px-4 py-10 text-center text-xs text-fg-muted">
            {filterQuery.trim() ? strings.browse.noMatches : strings.browse.emptyFolder}
          </div>
        ) : (
          <ul className="divide-y divide-line-soft max-h-[340px] overflow-y-auto">
            {rows.map((row) => {
              const isSelected = selectedPaths.has(row.path);
              const isOpening = row.entryIndex !== null && openingIndex === row.entryIndex;
              return (
                <li
                  key={row.path}
                  onDoubleClick={() => {
                    if (row.isDir) {
                      navigateToDir(row.path);
                    } else if (!row.isSymlink) {
                      void handleOpenFile(row);
                    }
                  }}
                  className={`grid grid-cols-[28px_minmax(0,1fr)_96px_32px] items-center gap-2 px-3 py-2 text-sm transition-colors select-none ${
                    isSelected ? "bg-active-fill" : "hover:bg-control"
                  }`}
                >
                  <label
                    className={`inline-flex items-center justify-center ${
                      row.isSymlink ? "cursor-not-allowed" : "cursor-pointer"
                    }`}
                    data-tooltip={row.isSymlink ? strings.browse.symlinkDisabled : undefined}
                  >
                    <input
                      type="checkbox"
                      aria-label={strings.browse.selectItem(row.name)}
                      checked={isSelected}
                      disabled={row.isSymlink}
                      onChange={() => toggleRowSelection(row.path)}
                      className="size-3.5 accent-[var(--color-accent-fill)] cursor-pointer disabled:opacity-40 disabled:cursor-not-allowed"
                    />
                  </label>

                  <div className="flex items-center gap-2 min-w-0">
                    {row.isDir ? (
                      <Folder className="size-4 shrink-0 text-fg-secondary" />
                    ) : row.isSymlink ? (
                      <Link2 className="size-4 shrink-0 text-fg-muted" />
                    ) : (
                      <FileIcon name={row.name} />
                    )}
                    <span className="truncate text-fg" data-tooltip={row.path}>
                      {row.name}
                    </span>
                    {row.parentHint && (
                      <span className="truncate text-xs text-fg-muted">{row.parentHint}</span>
                    )}
                    {row.encrypted && !archive.unlocked && !row.isDir && (
                      <KeyRound className="size-3 shrink-0 text-warning" />
                    )}
                    {row.isSymlink && (
                      <span className="shrink-0 rounded-[4px] bg-control px-1.5 py-0.5 text-[10px] font-medium text-fg-muted">
                        {strings.browse.symlinkBadge}
                      </span>
                    )}
                  </div>

                  <span className="text-right text-xs text-fg-muted tabular-nums whitespace-nowrap">
                    {row.isDir ? strings.browse.itemCount(row.fileCount) : formatBytes(row.size)}
                  </span>

                  <div className="flex items-center justify-end">
                    {!row.isDir && !row.isSymlink && (
                      <button
                        type="button"
                        aria-label={`${strings.browse.openFile}: ${row.name}`}
                        data-tooltip={strings.browse.openFile}
                        disabled={isOpening}
                        onClick={() => void handleOpenFile(row)}
                        className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-muted hover:text-fg hover:bg-control-hover cursor-pointer disabled:cursor-wait"
                      >
                        {isOpening ? (
                          <Loader2 className="size-3.5 animate-spin" />
                        ) : (
                          <ExternalLink className="size-3.5" />
                        )}
                      </button>
                    )}
                  </div>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {/* Bottom Selection Action Bar */}
      <div className="flex flex-wrap items-center justify-between gap-2 min-h-[32px]">
        {hasSelection ? (
          <>
            <div className="flex items-center gap-2 text-xs text-fg-secondary tabular-nums">
              <span>
                {strings.browse.selectionSummary(
                  selectionSummary.selectedItems,
                  selectionSummary.fileCount,
                  formatBytes(selectionSummary.totalBytes),
                )}
              </span>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => setSelectedPaths(new Set())}
              >
                {strings.browse.clearSelection}
              </Button>
            </div>
            <div className="flex items-center gap-1.5">
              <Button
                variant="secondary"
                size="md"
                loading={extractingSelected}
                onClick={() => void handleExtractSelectedTo(archive.folder)}
              >
                {strings.browse.extractSelectedHere}
              </Button>
              <Button
                variant={extractDrawerOpen ? "secondary" : "primary"}
                size="md"
                loading={extractingSelected}
                onClick={() => void handlePickAndExtractSelected()}
              >
                {strings.browse.extractSelectedTo}
              </Button>
            </div>
          </>
        ) : (
          <p className="text-xs text-fg-muted">{strings.browse.hint}</p>
        )}
      </div>
    </div>
  );
}
