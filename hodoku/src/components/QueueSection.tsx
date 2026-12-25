import { useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Clock,
  FolderPlus,
  Loader2,
  Pause,
  Play,
  Trash2,
} from "lucide-react";
import {
  defaultCollapsedGroups,
  groupQueueJobs,
  shouldShowGroupHeaders,
  type QueueGroupId,
} from "../queueGroups";
import { strings } from "../strings";
import type { ConflictAction, JobSnapshot } from "../types";
import { Button } from "./Button";
import { JobRow } from "./JobRow";

export interface QueueSectionProps {
  jobs: JobSnapshot[];
  hasExtracting: boolean;
  hasPaused: boolean;
  hasFinished: boolean;
  onAddArchives: () => void;
  onPauseAll: () => void;
  onResumeAll: () => void;
  onClearFinished: () => void;
  onPause: (id: number) => void;
  onResume: (id: number) => void;
  onCancel: (id: number) => void;
  onRetry: (id: number) => void;
  onRemove: (id: number) => void;
  onOpenFolder: (path: string) => void;
  onSubmitPassword: (id: number, password: string, saveForFuture: boolean) => void;
  onResolveConflict: (id: number, action: ConflictAction | null, applyToAll: boolean) => void;
}

function GroupIcon({ id, hasError }: { id: QueueGroupId; hasError: boolean }) {
  switch (id) {
    case "attention":
      return (
        <AlertTriangle
          className={`size-3.5 shrink-0 ${hasError ? "text-danger" : "text-warning"}`}
        />
      );
    case "extracting":
      return <Loader2 className="size-3.5 shrink-0 text-fg-secondary" />;
    case "waiting":
      return <Clock className="size-3.5 shrink-0 text-fg-muted" />;
    case "finished":
      return <CheckCircle2 className="size-3.5 shrink-0 text-fg-muted" />;
  }
}

export function QueueSection({
  jobs,
  hasExtracting,
  hasPaused,
  hasFinished,
  onAddArchives,
  onPauseAll,
  onResumeAll,
  onClearFinished,
  onPause,
  onResume,
  onCancel,
  onRetry,
  onRemove,
  onOpenFolder,
  onSubmitPassword,
  onResolveConflict,
}: QueueSectionProps) {
  const groups = groupQueueJobs(jobs);
  const showHeaders = shouldShowGroupHeaders(groups);
  const defaults = defaultCollapsedGroups(groups);
  const [overrides, setOverrides] = useState<Partial<Record<QueueGroupId, boolean>>>({});

  const hasActiveOrWaiting = groups.some((group) => group.id !== "finished");
  const isCollapsed = (id: QueueGroupId): boolean => {
    if (!showHeaders) return false;
    if (id === "finished" && !hasActiveOrWaiting) {
      return overrides.finished ?? false;
    }
    return overrides[id] ?? defaults[id];
  };

  const toggleGroup = (id: QueueGroupId) => {
    const current = isCollapsed(id);
    setOverrides((prev) => ({ ...prev, [id]: !current }));
  };

  const renderJobRow = (job: JobSnapshot) => (
    <JobRow
      key={job.id}
      job={job}
      onPause={onPause}
      onResume={onResume}
      onCancel={onCancel}
      onRetry={onRetry}
      onRemove={onRemove}
      onOpenFolder={onOpenFolder}
      onSubmitPassword={onSubmitPassword}
      onResolveConflict={onResolveConflict}
    />
  );

  return (
    <section className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="text-sm font-semibold text-fg">{strings.queue.heading}</h2>
        <div className="flex items-center gap-1.5">
          <Button variant="secondary" size="sm" onClick={onAddArchives}>
            <FolderPlus className="size-3.5" />
            {strings.queue.addFiles}
          </Button>
          {hasExtracting && (
            <Button variant="secondary" size="sm" onClick={onPauseAll}>
              <Pause className="size-3.5" />
              {strings.queue.pauseAll}
            </Button>
          )}
          {hasPaused && (
            <Button variant="secondary" size="sm" onClick={onResumeAll}>
              <Play className="size-3.5" />
              {strings.queue.resumeAll}
            </Button>
          )}
          {hasFinished && (
            <Button variant="ghost" size="sm" onClick={onClearFinished}>
              <Trash2 className="size-3.5" />
              {strings.queue.clearFinished}
            </Button>
          )}
        </div>
      </div>

      {!showHeaders ? (
        <div className="flex flex-col gap-2">{jobs.map(renderJobRow)}</div>
      ) : (
        <div className="flex flex-col gap-3">
          {groups.map((group) => {
            const collapsed = isCollapsed(group.id);
            const hasError =
              group.id === "attention" && group.jobs.some((job) => job.status.kind === "failed");
            return (
              <div key={group.id} className="flex flex-col gap-2">
                <button
                  type="button"
                  aria-expanded={!collapsed}
                  onClick={() => toggleGroup(group.id)}
                  className="flex w-full items-center gap-2 rounded-[6px] px-1.5 py-1 text-left text-xs font-medium text-fg-secondary hover:bg-control hover:text-fg transition-colors cursor-pointer"
                >
                  {collapsed ? (
                    <ChevronRight className="size-3.5 shrink-0 text-fg-muted" />
                  ) : (
                    <ChevronDown className="size-3.5 shrink-0 text-fg-muted" />
                  )}
                  <GroupIcon id={group.id} hasError={hasError} />
                  <span>{strings.queue.groups[group.id]}</span>
                  <span className="rounded-full bg-control px-1.5 py-0.5 text-[11px] text-fg-muted tabular-nums">
                    {group.jobs.length}
                  </span>
                  <span className="flex-1 border-t border-line-soft" />
                </button>
                {!collapsed && (
                  <div className="flex flex-col gap-2">{group.jobs.map(renderJobRow)}</div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
}
