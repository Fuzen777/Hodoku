import { useCallback, useEffect, useRef, useState } from "react";
import {
  Archive,
  ChevronDown,
  ChevronRight,
  Folder,
  FolderOpen,
  HardDrive,
  Home,
} from "lucide-react";
import type { ArchiveFolderNode } from "../../browseTree";
import { strings } from "../../strings";
import type { DirectoryListing, FsEntry, FsPlace } from "../../types";

export interface BrowseSidebarProps {
  width: number;
  onWidthChange: (nextWidth: number) => void;
  places: FsPlace[];
  activeFolder: string | null;
  activeArchivePath: string | null;
  activeArchiveName: string | null;
  activeArchiveDir: string;
  archiveFolderTree: ArchiveFolderNode[];
  onSelectFolder: (path: string) => void;
  onOpenArchive: (path: string) => void;
  onSelectArchiveDir: (dir: string) => void;
  onLoadDirectory: (path: string) => Promise<DirectoryListing>;
}

function normKey(raw: string): string {
  return raw.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
}

export function BrowseSidebar({
  width,
  onWidthChange,
  places,
  activeFolder,
  activeArchivePath,
  activeArchiveName,
  activeArchiveDir,
  archiveFolderTree,
  onSelectFolder,
  onOpenArchive,
  onSelectArchiveDir,
  onLoadDirectory,
}: BrowseSidebarProps) {
  const [expandedFolders, setExpandedFolders] = useState<Set<string>>(() => new Set());
  const [expandedArchiveDirs, setExpandedArchiveDirs] = useState<Set<string>>(() => new Set());
  const [childrenCache, setChildrenCache] = useState<Record<string, FsEntry[]>>({});
  const [loadingKeys, setLoadingKeys] = useState<Set<string>>(() => new Set());
  const resizingRef = useRef(false);

  const loadChildren = useCallback(
    async (folderPath: string) => {
      const key = normKey(folderPath);
      setLoadingKeys((prev) => {
        const next = new Set(prev);
        next.add(key);
        return next;
      });
      try {
        const listing = await onLoadDirectory(folderPath);
        setChildrenCache((prev) => ({ ...prev, [key]: listing.entries }));
      } catch {
        setChildrenCache((prev) => ({ ...prev, [key]: [] }));
      } finally {
        setLoadingKeys((prev) => {
          const next = new Set(prev);
          next.delete(key);
          return next;
        });
      }
    },
    [onLoadDirectory],
  );

  const toggleFolder = (folderPath: string) => {
    const key = normKey(folderPath);
    const willExpand = !expandedFolders.has(key);
    setExpandedFolders((prev) => {
      const next = new Set(prev);
      if (willExpand) next.add(key);
      else next.delete(key);
      return next;
    });
    if (willExpand && !(key in childrenCache)) {
      void loadChildren(folderPath);
    }
  };

  const toggleArchiveNode = (dirPath: string) => {
    setExpandedArchiveDirs((prev) => {
      const next = new Set(prev);
      if (next.has(dirPath)) next.delete(dirPath);
      else next.add(dirPath);
      return next;
    });
  };

  useEffect(() => {
    const onMove = (event: MouseEvent) => {
      if (!resizingRef.current) return;
      const clamped = Math.min(420, Math.max(180, event.clientX));
      onWidthChange(clamped);
    };
    const onUp = () => {
      resizingRef.current = false;
      document.body.style.cursor = "";
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [onWidthChange]);

  const activeFolderKey = activeFolder ? normKey(activeFolder) : null;
  const activeArchiveKey = activeArchivePath ? normKey(activeArchivePath) : null;

  const renderArchiveSubtree = (nodes: ArchiveFolderNode[], depth: number) =>
    nodes.map((node) => {
      const isExpanded = expandedArchiveDirs.has(node.path);
      const isSelected = activeArchiveDir === node.path;
      const hasChildren = node.children.length > 0;
      return (
        <div key={node.path}>
          <div
            className={`flex items-center gap-1 rounded-[6px] pr-2 py-1 text-[12.5px] cursor-pointer select-none transition-colors ${
              isSelected
                ? "bg-active-fill text-fg font-medium"
                : "text-fg-secondary hover:bg-control hover:text-fg"
            }`}
            style={{ paddingLeft: `${depth * 14 + 6}px` }}
            onClick={() => onSelectArchiveDir(node.path)}
          >
            {hasChildren ? (
              <button
                type="button"
                aria-label={node.name}
                onClick={(event) => {
                  event.stopPropagation();
                  toggleArchiveNode(node.path);
                }}
                className="inline-flex size-4 shrink-0 items-center justify-center rounded text-fg-muted hover:text-fg cursor-pointer"
              >
                {isExpanded ? (
                  <ChevronDown className="size-3" />
                ) : (
                  <ChevronRight className="size-3" />
                )}
              </button>
            ) : (
              <span className="size-4 shrink-0" />
            )}
            {isSelected ? (
              <FolderOpen className="size-3.5 shrink-0 text-fg-secondary" />
            ) : (
              <Folder className="size-3.5 shrink-0 text-fg-muted" />
            )}
            <span className="truncate" data-tooltip={node.path}>
              {node.name}
            </span>
          </div>
          {hasChildren && isExpanded && renderArchiveSubtree(node.children, depth + 1)}
        </div>
      );
    });

  const renderFsEntries = (entries: FsEntry[], depth: number) =>
    entries.map((entry) => {
      const key = normKey(entry.path);
      if (entry.kind === "folder") {
        const isExpanded = expandedFolders.has(key);
        const isActive = activeFolderKey === key && !activeArchiveKey;
        const children = childrenCache[key];
        const isLoading = loadingKeys.has(key);
        return (
          <div key={entry.path}>
            <div
              className={`flex items-center gap-1 rounded-[6px] pr-2 py-1 text-[12.5px] cursor-pointer select-none transition-colors ${
                isActive
                  ? "bg-active-fill text-fg font-medium"
                  : "text-fg-secondary hover:bg-control hover:text-fg"
              }`}
              style={{ paddingLeft: `${depth * 14 + 6}px` }}
              onClick={() => onSelectFolder(entry.path)}
            >
              <button
                type="button"
                aria-label={entry.name}
                onClick={(event) => {
                  event.stopPropagation();
                  toggleFolder(entry.path);
                }}
                className="inline-flex size-4 shrink-0 items-center justify-center rounded text-fg-muted hover:text-fg cursor-pointer"
              >
                {isExpanded ? (
                  <ChevronDown className="size-3" />
                ) : (
                  <ChevronRight className="size-3" />
                )}
              </button>
              {isActive ? (
                <FolderOpen className="size-3.5 shrink-0 text-fg-secondary" />
              ) : (
                <Folder className="size-3.5 shrink-0 text-fg-muted" />
              )}
              <span className="truncate" data-tooltip={entry.path}>
                {entry.name}
              </span>
            </div>
            {isExpanded && (
              <div>
                {isLoading && !children ? (
                  <p
                    className="py-1 text-[11px] text-fg-muted"
                    style={{ paddingLeft: `${(depth + 1) * 14 + 24}px` }}
                  >
                    …
                  </p>
                ) : children && children.length > 0 ? (
                  renderFsEntries(children, depth + 1)
                ) : null}
              </div>
            )}
          </div>
        );
      }

      const isOpenArchive = activeArchiveKey === key;
      return (
        <div key={entry.path}>
          <div
            className={`flex items-center gap-1.5 rounded-[6px] pr-2 py-1 text-[12.5px] cursor-pointer select-none transition-colors ${
              isOpenArchive && activeArchiveDir === ""
                ? "bg-active-fill text-fg font-medium"
                : isOpenArchive
                  ? "text-fg font-medium hover:bg-control"
                  : "text-fg-secondary hover:bg-control hover:text-fg"
            }`}
            style={{ paddingLeft: `${depth * 14 + 22}px` }}
            onClick={() => onOpenArchive(entry.path)}
          >
            <Archive className="size-3.5 shrink-0 text-accent" />
            <span className="truncate" data-tooltip={entry.path}>
              {entry.name}
            </span>
          </div>
          {isOpenArchive && archiveFolderTree.length > 0 && (
            <div className="mt-0.5">{renderArchiveSubtree(archiveFolderTree, depth + 1)}</div>
          )}
        </div>
      );
    });

  const quickPlaces = places.filter((p) => p.kind === "quickAccess");
  const drives = places.filter((p) => p.kind === "drive");

  return (
    <aside
      style={{ width }}
      className="relative flex shrink-0 flex-col border-r border-line bg-surface select-none overflow-hidden"
    >
      <div className="flex-1 overflow-y-auto px-2 py-2.5 flex flex-col gap-3">
        {places.length > 0 && (
          <div className="flex flex-col gap-0.5">
            <span className="px-2 pb-1 text-[11px] font-medium uppercase tracking-wide text-fg-muted">
              {strings.browse.sidebarPlaces}
            </span>
            {quickPlaces.map((place) => {
              const key = normKey(place.path);
              const isActive = activeFolderKey === key && !activeArchiveKey;
              return (
                <button
                  key={place.path}
                  type="button"
                  onClick={() => onSelectFolder(place.path)}
                  className={`flex items-center gap-2 rounded-[6px] px-2 py-1.5 text-[12.5px] text-left cursor-pointer transition-colors ${
                    isActive
                      ? "bg-active-fill text-fg font-medium"
                      : "text-fg-secondary hover:bg-control hover:text-fg"
                  }`}
                >
                  <Home className="size-3.5 shrink-0 text-fg-muted" />
                  <span className="truncate" data-tooltip={place.path}>
                    {place.label}
                  </span>
                </button>
              );
            })}
            {drives.map((drive) => {
              const key = normKey(drive.path);
              const isExpanded = expandedFolders.has(key);
              const isActive = activeFolderKey === key && !activeArchiveKey;
              const children = childrenCache[key];
              return (
                <div key={drive.path}>
                  <div
                    onClick={() => onSelectFolder(drive.path)}
                    className={`flex items-center gap-1 rounded-[6px] px-1 py-1 text-[12.5px] cursor-pointer transition-colors ${
                      isActive
                        ? "bg-active-fill text-fg font-medium"
                        : "text-fg-secondary hover:bg-control hover:text-fg"
                    }`}
                  >
                    <button
                      type="button"
                      aria-label={drive.label}
                      onClick={(event) => {
                        event.stopPropagation();
                        toggleFolder(drive.path);
                      }}
                      className="inline-flex size-4 shrink-0 items-center justify-center rounded text-fg-muted hover:text-fg cursor-pointer"
                    >
                      {isExpanded ? (
                        <ChevronDown className="size-3" />
                      ) : (
                        <ChevronRight className="size-3" />
                      )}
                    </button>
                    <HardDrive className="size-3.5 shrink-0 text-fg-muted" />
                    <span className="truncate" data-tooltip={drive.path}>
                      {drive.label}
                    </span>
                  </div>
                  {isExpanded && children && children.length > 0 && renderFsEntries(children, 1)}
                </div>
              );
            })}
          </div>
        )}

        {activeArchivePath && activeArchiveName && (
          <div className="flex flex-col gap-0.5">
            <span className="px-2 pb-1 text-[11px] font-medium uppercase tracking-wide text-fg-muted">
              {strings.browse.sidebarArchiveContents}
            </span>
            <button
              type="button"
              onClick={() => onSelectArchiveDir("")}
              className={`flex items-center gap-2 rounded-[6px] px-2 py-1.5 text-[12.5px] text-left cursor-pointer transition-colors ${
                activeArchiveDir === ""
                  ? "bg-active-fill text-fg font-medium"
                  : "text-fg-secondary hover:bg-control hover:text-fg"
              }`}
            >
              <Archive className="size-3.5 shrink-0 text-accent" />
              <span className="truncate" data-tooltip={activeArchivePath}>
                {activeArchiveName}
              </span>
            </button>
            {renderArchiveSubtree(archiveFolderTree, 1)}
          </div>
        )}
      </div>

      {/* Resize handle */}
      <div
        role="separator"
        aria-orientation="vertical"
        onMouseDown={() => {
          resizingRef.current = true;
          document.body.style.cursor = "col-resize";
        }}
        className="absolute inset-y-0 right-0 w-1 cursor-col-resize hover:bg-progress-fill/60 transition-colors"
      />
    </aside>
  );
}
