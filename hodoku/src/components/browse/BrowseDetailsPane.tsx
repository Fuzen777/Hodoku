import { ExternalLink, FolderOpen, FolderSearch, KeyRound } from "lucide-react";
import { formatBytes, formatDateTime, formatRatio } from "../../format";
import { strings } from "../../strings";
import type { BrowseArchiveInfo, UnpackPlace } from "../../types";
import { Button } from "../Button";
import { EntryIcon } from "./BrowseIcons";

export interface DetailsItem {
  name: string;
  path: string;
  isDir: boolean;
  isSymlink: boolean;
  isArchive: boolean;
  typeLabel: string;
  size: number | null;
  packedSize: number | null;
  modifiedMs: number | null;
  method: string | null;
  crc: string | null;
  encrypted: boolean;
  partsCount?: number;
}

export interface BrowseDetailsPaneProps {
  preview?: React.ReactNode;
  selectedItem: DetailsItem | null;
  selectionCount: number;
  selectionSummaryLabel: string | null;
  archive: BrowseArchiveInfo | null;
  inFolderMode: boolean;
  onOpenSelected?: () => void;
  onExtractSelectedFolderArchive?: (place: UnpackPlace) => void;
  onRevealInExplorer?: (path: string) => void;
}

function MetaRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-start justify-between gap-2 text-xs">
      <span className="shrink-0 text-fg-muted">{label}</span>
      <span className="text-right text-fg tabular-nums break-all">{value}</span>
    </div>
  );
}

export function BrowseDetailsPane({
  preview,
  selectedItem,
  selectionCount,
  selectionSummaryLabel,
  archive,
  inFolderMode,
  onOpenSelected,
  onExtractSelectedFolderArchive,
  onRevealInExplorer,
}: BrowseDetailsPaneProps) {
  return (
    <aside className="flex w-[248px] shrink-0 flex-col border-l border-line bg-surface overflow-y-auto">
      <div className="border-b border-line-soft px-3.5 py-2.5 text-xs font-semibold text-fg">
        {strings.browse.detailsHeading}
      </div>

      <div className="flex flex-1 flex-col gap-4 p-3.5">
        {selectionCount > 1 ? (
          <div className="flex flex-col gap-2">
            <p className="text-sm font-medium text-fg tabular-nums">
              {strings.browse.itemCount(selectionCount)}
            </p>
            {selectionSummaryLabel && (
              <p className="text-xs text-fg-secondary tabular-nums">{selectionSummaryLabel}</p>
            )}
          </div>
        ) : selectedItem ? (
          <>
            {preview}
            <div className="flex flex-col items-center gap-2 rounded-[10px] border border-line-soft bg-control px-3 py-5 text-center">
              <EntryIcon
                name={selectedItem.name}
                isDir={selectedItem.isDir}
                isSymlink={selectedItem.isSymlink}
                isArchive={selectedItem.isArchive}
                className="size-10 text-fg-secondary"
              />
              <p
                className="w-full break-words text-xs font-semibold text-fg"
                data-tooltip={selectedItem.path}
              >
                {selectedItem.name}
              </p>
              {selectedItem.encrypted && (
                <span className="inline-flex items-center gap-1 rounded-[4px] bg-warning-fill border border-warning-border px-1.5 py-0.5 text-[10px] font-medium text-warning">
                  <KeyRound className="size-3" />
                  {strings.browse.encryptedBadge}
                </span>
              )}
            </div>

            <div className="flex flex-col gap-2 border-t border-line-soft pt-3">
              <MetaRow label={strings.browse.detailsType} value={selectedItem.typeLabel} />
              {selectedItem.size !== null && (
                <MetaRow label={strings.browse.detailsSize} value={formatBytes(selectedItem.size)} />
              )}
              {selectedItem.packedSize !== null && (
                <MetaRow
                  label={strings.browse.detailsPacked}
                  value={formatBytes(selectedItem.packedSize)}
                />
              )}
              {selectedItem.size !== null && selectedItem.packedSize !== null && (
                <MetaRow
                  label={strings.browse.detailsRatio}
                  value={formatRatio(selectedItem.size, selectedItem.packedSize)}
                />
              )}
              {selectedItem.method && (
                <MetaRow label={strings.browse.detailsMethod} value={selectedItem.method} />
              )}
              {selectedItem.crc && (
                <MetaRow label={strings.browse.detailsCrc} value={selectedItem.crc} />
              )}
              {selectedItem.modifiedMs !== null && (
                <MetaRow
                  label={strings.browse.detailsModified}
                  value={formatDateTime(selectedItem.modifiedMs)}
                />
              )}
              {selectedItem.partsCount !== undefined && selectedItem.partsCount > 1 && (
                <MetaRow
                  label={strings.browse.detailsParts}
                  value={String(selectedItem.partsCount)}
                />
              )}
              {!inFolderMode && !selectedItem.isDir && (
                <MetaRow
                  label={strings.browse.detailsEncrypted}
                  value={selectedItem.encrypted ? strings.browse.detailsYes : strings.browse.detailsNo}
                />
              )}
            </div>

            <div className="mt-auto flex flex-col gap-1.5 pt-2 border-t border-line-soft">
              {inFolderMode && selectedItem.isArchive && onExtractSelectedFolderArchive && (
                <>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => onExtractSelectedFolderArchive("smart")}
                  >
                    {strings.browse.extractSmart}
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => onExtractSelectedFolderArchive("archiveFolder")}
                  >
                    {strings.browse.extractToFolder}
                  </Button>
                </>
              )}
              {inFolderMode && onRevealInExplorer && (
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => onRevealInExplorer(selectedItem.path)}
                >
                  <FolderOpen className="size-3.5" />
                  {strings.browse.showInExplorer}
                </Button>
              )}
              {!inFolderMode && !selectedItem.isDir && !selectedItem.isSymlink && onOpenSelected && (
                <Button variant="secondary" size="sm" onClick={onOpenSelected}>
                  {selectedItem.isArchive ? (
                    <>
                      <FolderSearch className="size-3.5" />
                      {strings.browse.browseContents}
                    </>
                  ) : (
                    <>
                      <ExternalLink className="size-3.5" />
                      {strings.browse.openFile}
                    </>
                  )}
                </Button>
              )}
            </div>
          </>
        ) : archive ? (
          <div className="flex flex-col gap-2">
            <div className="flex flex-col items-center gap-2 rounded-[10px] border border-line-soft bg-control px-3 py-5 text-center">
              <EntryIcon name={archive.name} isArchive className="size-10 text-accent" />
              <p className="w-full break-words text-xs font-semibold text-fg">{archive.name}</p>
            </div>
            <div className="flex flex-col gap-2 border-t border-line-soft pt-3">
              <MetaRow label={strings.browse.detailsType} value={`${archive.format} Archive`} />
              <MetaRow label={strings.browse.detailsSize} value={formatBytes(archive.sizeBytes)} />
              <MetaRow label={strings.browse.colName} value={strings.browse.fileCount(archive.totalFiles)} />
              {archive.partsCount > 1 && (
                <MetaRow label={strings.browse.detailsParts} value={String(archive.partsCount)} />
              )}
              <MetaRow
                label={strings.browse.detailsEncrypted}
                value={archive.hasEncrypted ? strings.browse.detailsYes : strings.browse.detailsNo}
              />
            </div>
          </div>
        ) : (
          <p className="text-xs text-fg-muted">{strings.browse.detailsEmpty}</p>
        )}
      </div>
    </aside>
  );
}
