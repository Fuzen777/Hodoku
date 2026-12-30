import { useState } from "react";
import { Archive, FolderOpen, FolderSearch, RotateCcw, ShieldCheck, Trash2, X } from "lucide-react";
import { formatBytes } from "../format";
import { strings } from "../strings";
import type { StagedArchive, UnpackPlace } from "../types";
import { Button } from "./Button";
import { SegmentedControl } from "./SegmentedControl";

export interface StagedPanelProps {
  onTestArchives?: (paths: string[]) => void;
  staged: StagedArchive[];
  defaultPlace: UnpackPlace;
  defaultDelete: boolean;
  onPickFolder: () => Promise<string | null>;
  onBrowseArchive?: (archivePath: string) => void;
  onRemoveStaged: (archivePath: string) => void;
  onClearStaged: () => void;
  onExtract: (place: UnpackPlace, deleteAfter: boolean, targetFolder: string | null) => void;
}

const PLACE_OPTIONS = [
  { value: "smart" as const, label: strings.staged.placeSmart, tooltip: strings.staged.placeSmartHint },
  { value: "archiveFolder" as const, label: strings.staged.placeFolder, tooltip: strings.staged.placeFolderHint },
  { value: "inPlace" as const, label: strings.staged.placeHere, tooltip: strings.staged.placeHereHint },
];

export function StagedPanel({
  staged,
  defaultPlace,
  defaultDelete,
  onPickFolder,
  onBrowseArchive,
  onTestArchives,
  onRemoveStaged,
  onClearStaged,
  onExtract,
}: StagedPanelProps) {
  const [place, setPlace] = useState<UnpackPlace>(defaultPlace);
  const [deleteAfter, setDeleteAfter] = useState<boolean>(defaultDelete);
  const [targetFolder, setTargetFolder] = useState<string | null>(null);

  const placeHint =
    place === "smart"
      ? strings.staged.placeSmartHint
      : place === "archiveFolder"
        ? strings.staged.placeFolderHint
        : strings.staged.placeHereHint;

  return (
    <section className="rounded-[12px] border border-line bg-surface p-4 flex flex-col gap-4">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="text-sm font-semibold text-fg">{strings.staged.title}</h2>
          <p className="text-xs text-fg-secondary">
            {staged.length === 1
              ? strings.staged.subtitleOne
              : strings.staged.subtitleMany(staged.length)}
          </p>
        </div>
        <Button variant="ghost" size="sm" onClick={onClearStaged}>
          <Trash2 className="size-3.5" />
          {strings.staged.clear}
        </Button>
      </div>

      <ul className="flex flex-col gap-1.5 max-h-48 overflow-y-auto pr-1">
        {staged.map((item) => (
          <li
            key={item.archivePath}
            className="flex items-center gap-2.5 rounded-[8px] border border-line-soft bg-control px-3 py-2"
          >
            <Archive className="size-4 shrink-0 text-fg-muted" />
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2 min-w-0">
                <span className="truncate text-sm font-medium text-fg" data-tooltip={item.archivePath}>
                  {item.name}
                </span>
                <span className="shrink-0 rounded-[4px] bg-active-fill px-1.5 py-0.5 text-[10px] font-medium text-fg-secondary">
                  {item.format}
                </span>
                {item.partsCount > 1 && (
                  <span className="shrink-0 text-[11px] text-fg-muted tabular-nums">
                    {strings.queue.partsCount(item.partsCount)}
                  </span>
                )}
              </div>
              <div className="truncate text-xs text-fg-muted tabular-nums">
                {formatBytes(item.sizeBytes)} · {item.folder}
              </div>
            </div>
            <div className="flex items-center gap-0.5 shrink-0">
              {onTestArchives && (
                <button type="button" aria-label={strings.browse.testArchive} data-tooltip={strings.browse.testArchive}
                  className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-muted hover:text-fg hover:bg-control-hover cursor-pointer"
                  onClick={() => onTestArchives([item.archivePath])}>
                  <ShieldCheck className="size-3.5" />
                </button>
              )}
              {onBrowseArchive && (
                <button
                  type="button"
                  aria-label={strings.staged.browseItem}
                  data-tooltip={strings.staged.browseItem}
                  onClick={() => onBrowseArchive(item.archivePath)}
                  className="inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] text-fg-muted hover:text-fg hover:bg-control-hover cursor-pointer"
                >
                  <FolderSearch className="size-3.5" />
                </button>
              )}
              <button
                type="button"
                aria-label={strings.staged.removeItem}
                data-tooltip={strings.staged.removeItem}
                onClick={() => onRemoveStaged(item.archivePath)}
                className="inline-flex size-7 shrink-0 items-center justify-center rounded-[6px] text-fg-muted hover:text-fg hover:bg-control-hover cursor-pointer"
              >
                <X className="size-3.5" />
              </button>
            </div>
          </li>
        ))}
      </ul>

      <div className="flex flex-col gap-3 border-t border-line-soft pt-3">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex flex-col gap-1">
            <span className="text-xs font-medium text-fg-secondary">{strings.staged.placeLabel}</span>
            <SegmentedControl
              ariaLabel={strings.staged.placeLabel}
              options={PLACE_OPTIONS}
              value={place}
              onChange={setPlace}
            />
          </div>

          <div className="flex flex-col gap-1 flex-1 min-w-[200px]">
            <span className="text-xs font-medium text-fg-secondary">{strings.staged.outputLabel}</span>
            <div className="flex items-center gap-1.5">
              <div
                className="flex h-8 flex-1 min-w-0 items-center rounded-[8px] border border-line bg-control px-2.5 text-xs text-fg-secondary truncate"
                data-tooltip={targetFolder ?? strings.staged.outputDefault}
              >
                <span className="truncate">{targetFolder ?? strings.staged.outputDefault}</span>
              </div>
              <Button
                variant="secondary"
                size="sm"
                className="h-8"
                onClick={async () => {
                  const chosen = await onPickFolder();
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

        <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
          <label className="flex items-start gap-2 cursor-pointer select-none">
            <input
              type="checkbox"
              checked={deleteAfter}
              onChange={(event) => setDeleteAfter(event.target.checked)}
              className="mt-0.5 size-4 accent-[var(--color-accent-fill)] cursor-pointer"
            />
            <span className="flex flex-col">
              <span className="text-sm font-medium text-fg">{strings.staged.deleteAfter}</span>
              <span className="text-xs text-fg-muted">{strings.staged.deleteAfterHint}</span>
            </span>
          </label>

          <Button
            variant="primary"
            size="md"
            onClick={() => onExtract(place, deleteAfter, targetFolder)}
          >
            {deleteAfter ? strings.staged.extractAndDelete : strings.staged.extract}
          </Button>
        </div>
      </div>
    </section>
  );
}
