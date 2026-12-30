import { useState, type FormEvent } from "react";
import {
  AlertCircle,
  AlertTriangle,
  Archive,
  CheckCircle2,
  Eye,
  EyeOff,
  FolderOpen,
  KeyRound,
  Pause,
  Play,
  RotateCw,
  Trash2,
  X,
} from "lucide-react";
import { formatBytes, formatEta, formatPercent, formatSpeed, progressFraction } from "../format";
import { strings } from "../strings";
import type { ConflictAction, JobSnapshot } from "../types";
import { Button } from "./Button";
import { ProgressBar } from "./ProgressBar";

export interface JobRowProps {
  job: JobSnapshot;
  onPause: (id: number) => void;
  onResume: (id: number) => void;
  onCancel: (id: number) => void;
  onRetry: (id: number) => void;
  onRemove: (id: number) => void;
  onOpenFolder: (path: string) => void;
  onSubmitPassword: (id: number, password: string, saveForFuture: boolean) => void;
  onResolveConflict: (id: number, action: ConflictAction | null, applyToAll: boolean) => void;
}

export function JobRow({
  job,
  onPause,
  onResume,
  onCancel,
  onRetry,
  onRemove,
  onOpenFolder,
  onSubmitPassword,
  onResolveConflict,
}: JobRowProps) {
  const [passwordInput, setPasswordInput] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [saveForFuture, setSaveForFuture] = useState(true);
  const [applyToAll, setApplyToAll] = useState(false);

  const { status, progress } = job;
  const conflict = status.kind === "needsConflict" ? status.conflict : null;
  const canMerge = conflict?.existingIsDir && conflict.incomingIsDir;
  const differing = conflict?.differingFiles ?? 0;
  const fraction = progressFraction(progress);

  const handlePasswordSubmit = (event: FormEvent) => {
    event.preventDefault();
    if (!passwordInput) return;
    onSubmitPassword(job.id, passwordInput, saveForFuture);
    setPasswordInput("");
  };

  const renderStatusBadge = () => {
    if (status.kind === "done") {
      if (status.skipped.length > 0) {
        return (
          <span className="inline-flex items-center gap-1 text-xs font-medium text-warning">
            <AlertTriangle className="size-3.5" />
            {strings.queue.doneSkipped(status.skipped.length)}
          </span>
        );
      }
      return (
        <span className="inline-flex items-center gap-1 text-xs font-medium text-success">
          <CheckCircle2 className="size-3.5" />
          {job.testOnly ? "Passed" : status.deleted ? strings.queue.doneDeleted : strings.queue.done}
        </span>
      );
    }
    if (status.kind === "failed") {
      return (
        <span className="inline-flex items-center gap-1 text-xs font-medium text-danger">
          <AlertCircle className="size-3.5" />
          Error
        </span>
      );
    }
    if (status.kind === "needsPassword") {
      return (
        <span className="inline-flex items-center gap-1 text-xs font-medium text-warning">
          <KeyRound className="size-3.5" />
          {strings.password.prompt}
        </span>
      );
    }
    if (status.kind === "needsConflict") {
      return (
        <span className="inline-flex items-center gap-1 text-xs font-medium text-warning">
          <AlertTriangle className="size-3.5" />
          {status.conflict.existingIsDir
            ? strings.conflict.promptFolder
            : strings.conflict.promptFile}
        </span>
      );
    }
    if (status.kind === "paused") {
      return <span className="text-xs text-warning">{strings.queue.paused}</span>;
    }
    if (status.kind === "cancelled") {
      return <span className="text-xs text-fg-muted">{strings.queue.cancelled}</span>;
    }
    if (status.kind === "queued") {
      return <span className="text-xs text-fg-muted">{strings.queue.queued}</span>;
    }
    return <span className="text-xs text-fg-secondary">{job.testOnly ? "Testing…" : strings.queue.extracting}</span>;
  };

  const borderClass =
    status.kind === "failed"
      ? "border-danger-border"
      : status.kind === "needsPassword" || status.kind === "needsConflict"
        ? "border-warning-border"
        : "border-line";

  return (
    <article className={`rounded-[12px] border ${borderClass} bg-surface p-3.5 flex flex-col gap-2.5`}>
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-start gap-2.5 min-w-0 flex-1">
          <Archive className="mt-0.5 size-4 shrink-0 text-fg-muted" />
          <div className="min-w-0 flex-1">
            <div className="flex flex-wrap items-center gap-1.5 min-w-0">
              <span className="truncate text-sm font-medium text-fg" data-tooltip={job.archivePath}>
                {job.testOnly ? "Test · " : ""}{job.name}
              </span>
              <span className="shrink-0 rounded-[4px] bg-control px-1.5 py-0.5 text-[10px] font-medium text-fg-secondary">
                {job.format}
              </span>
              <span className="shrink-0 rounded-[4px] bg-control px-1.5 py-0.5 text-[10px] font-medium text-fg-muted">
                {job.drive}
              </span>
              {job.partsCount > 1 && (
                <span className="shrink-0 text-[11px] text-fg-muted tabular-nums">
                  {strings.queue.partsCount(job.partsCount)}
                </span>
              )}
              {job.selectedCount != null && (
                <span className="shrink-0 rounded-[4px] bg-control px-1.5 py-0.5 text-[10px] font-medium text-fg-secondary tabular-nums">
                  {strings.queue.selectedCount(job.selectedCount)}
                </span>
              )}
            </div>
            <div className="mt-0.5 flex flex-wrap items-center gap-2 text-xs text-fg-secondary tabular-nums">
              {renderStatusBadge()}
              {status.kind === "extracting" || status.kind === "paused" ? (
                <>
                  <span>· {formatPercent(progress)}</span>
                  {progress.bytesTotal > 0 && (
                    <span>
                      · {formatBytes(progress.bytesDone)} / {formatBytes(progress.bytesTotal)}
                    </span>
                  )}
                  {progress.filesTotal > 0 && (
                    <span>
                      · {progress.filesDone} / {progress.filesTotal} files
                    </span>
                  )}
                  {status.kind === "extracting" && job.bytesPerSec > 0 && (
                    <>
                      <span>· {formatSpeed(job.bytesPerSec)}</span>
                      <span>· {formatEta(job.etaSeconds)}</span>
                    </>
                  )}
                </>
              ) : status.kind === "done" ? (
                <span className="truncate text-fg-muted" data-tooltip={status.placed}>
                  · {status.files} {status.files === 1 ? "file" : "files"} · {formatBytes(status.bytes)}
                </span>
              ) : null}
            </div>
          </div>
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {status.kind === "extracting" && (
            <button
              type="button"
              aria-label={strings.queue.pause}
              data-tooltip={strings.queue.pause}
              onClick={() => onPause(job.id)}
              className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-secondary hover:text-fg hover:bg-control cursor-pointer"
            >
              <Pause className="size-3.5" />
            </button>
          )}
          {status.kind === "paused" && (
            <button
              type="button"
              aria-label={strings.queue.resume}
              data-tooltip={strings.queue.resume}
              onClick={() => onResume(job.id)}
              className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-secondary hover:text-fg hover:bg-control cursor-pointer"
            >
              <Play className="size-3.5" />
            </button>
          )}
          {(status.kind === "queued" || status.kind === "extracting" || status.kind === "paused") && (
            <button
              type="button"
              aria-label={strings.queue.cancel}
              data-tooltip={strings.queue.cancel}
              onClick={() => onCancel(job.id)}
              className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-muted hover:text-danger hover:bg-control cursor-pointer"
            >
              <Trash2 className="size-3.5" />
            </button>
          )}
          {status.kind === "done" && !job.testOnly && (
            <button
              type="button"
              aria-label={strings.queue.openFolder}
              data-tooltip={strings.queue.openFolder}
              onClick={() => onOpenFolder(status.placed)}
              className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-secondary hover:text-fg hover:bg-control cursor-pointer"
            >
              <FolderOpen className="size-3.5" />
            </button>
          )}
          {(status.kind === "failed" || status.kind === "cancelled") && (
            <button
              type="button"
              aria-label={strings.queue.retry}
              data-tooltip={strings.queue.retry}
              onClick={() => onRetry(job.id)}
              className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-secondary hover:text-fg hover:bg-control cursor-pointer"
            >
              <RotateCw className="size-3.5" />
            </button>
          )}
          {(status.kind === "done" || status.kind === "failed" || status.kind === "cancelled") && (
            <button
              type="button"
              aria-label={strings.queue.remove}
              data-tooltip={strings.queue.remove}
              onClick={() => onRemove(job.id)}
              className="inline-flex size-7 items-center justify-center rounded-[6px] text-fg-muted hover:text-fg hover:bg-control cursor-pointer"
            >
              <X className="size-3.5" />
            </button>
          )}
        </div>
      </div>

      {(status.kind === "extracting" || status.kind === "paused") && (
        <ProgressBar value={fraction} ariaLabel={`${job.name} progress`} />
      )}

      {status.kind === "failed" && (
        <div className="rounded-[8px] border border-danger-border bg-danger-fill px-3 py-2 text-xs text-fg select-text">
          <p className="whitespace-pre-wrap break-words">{status.message}</p>
        </div>
      )}

      {status.kind === "needsPassword" && (
        <form
          onSubmit={handlePasswordSubmit}
          className="rounded-[8px] border border-warning-border bg-warning-fill p-3 flex flex-col gap-2.5"
        >
          {status.wrongAttempts > 0 && (
            <p className="text-xs text-warning">{strings.password.wrongPrompt(status.wrongAttempts)}</p>
          )}
          <div className="flex items-center gap-2">
            <div className="relative flex-1">
              <input
                type={showPassword ? "text" : "password"}
                value={passwordInput}
                onChange={(event) => setPasswordInput(event.target.value)}
                placeholder={strings.password.placeholder}
                autoFocus
                className="h-8 w-full rounded-[8px] border border-line bg-control pl-2.5 pr-8 text-sm text-fg outline-none focus:border-progress-fill"
              />
              <button
                type="button"
                aria-label={showPassword ? strings.password.hide : strings.password.show}
                data-tooltip={showPassword ? strings.password.hide : strings.password.show}
                onClick={() => setShowPassword((prev) => !prev)}
                className="absolute right-1 top-1 inline-flex size-6 items-center justify-center rounded-[4px] text-fg-muted hover:text-fg cursor-pointer"
              >
                {showPassword ? <EyeOff className="size-3.5" /> : <Eye className="size-3.5" />}
              </button>
            </div>
            <Button type="submit" variant="primary" size="sm" disabled={!passwordInput} className="h-8">
              {strings.password.unlock}
            </Button>
            <Button variant="ghost" size="sm" className="h-8" onClick={() => onCancel(job.id)}>
              {strings.password.cancel}
            </Button>
          </div>
          <label className="inline-flex items-center gap-2 text-xs text-fg-secondary cursor-pointer select-none w-fit">
            <input
              type="checkbox"
              checked={saveForFuture}
              onChange={(event) => setSaveForFuture(event.target.checked)}
              className="size-3.5 accent-[var(--color-accent-fill)] cursor-pointer"
            />
            <span>{strings.password.saveForFuture}</span>
          </label>
        </form>
      )}

      {status.kind === "needsConflict" && (
        <div className="rounded-[8px] border border-warning-border bg-warning-fill p-3 flex flex-col gap-2.5">
          <div className="text-xs text-fg">
            <p className="font-medium break-all">
              {differing ? `${differing} differing file(s) · First: ${status.conflict.existingPath}` : strings.conflict.detail(status.conflict.existingPath)}
            </p>
            <p className="mt-0.5 text-fg-secondary">
              {differing ? "Choose once for all differing files. Keep Existing retains the archive." : strings.conflict.replaceHint}
            </p>
          </div>
          <div className="flex flex-wrap items-center justify-between gap-2">
            {!differing && <label className="inline-flex items-center gap-2 text-xs text-fg-secondary cursor-pointer select-none">
              <input
                type="checkbox"
                checked={applyToAll}
                onChange={(event) => setApplyToAll(event.target.checked)}
                className="size-3.5 accent-[var(--color-accent-fill)] cursor-pointer"
              />
              <span>{strings.conflict.applyToAll}</span>
            </label>}
            <div className="flex flex-wrap items-center gap-1.5">
              <Button
                variant="secondary"
                size="sm"
                onClick={() => onResolveConflict(job.id, "replace", !differing && applyToAll)}
              >
                {strings.conflict.replace}
              </Button>
              {differing > 0 && <Button
                variant="secondary"
                size="sm"
                onClick={() => onResolveConflict(job.id, "skip", false)}
              >
                Keep Existing
              </Button>}
              <Button
                variant={canMerge ? "secondary" : "primary"}
                size="sm"
                onClick={() => onResolveConflict(job.id, "keepBoth", !differing && applyToAll)}
              >
                {strings.conflict.keepBoth}
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => onResolveConflict(job.id, null, false)}
              >
                {strings.conflict.cancel}
              </Button>
              {canMerge && (
                <Button size="sm" variant="primary" onClick={() => onResolveConflict(job.id, "merge", applyToAll)}>
                  Merge
                </Button>
              )}
            </div>
          </div>
        </div>
      )}
    </article>
  );
}
