import { useState, type FormEvent } from "react";
import { Eye, EyeOff, KeyRound } from "lucide-react";
import { strings } from "../strings";
import type { UpfrontPasswordPrompt } from "../types";
import { Button } from "./Button";

export interface UpfrontPasswordCardProps {
  prompt: UpfrontPasswordPrompt;
  onSubmit: (password: string, saveForFuture: boolean) => Promise<void>;
  onSkip: () => void;
}

export function UpfrontPasswordCard({ prompt, onSubmit, onSkip }: UpfrontPasswordCardProps) {
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [saveForFuture, setSaveForFuture] = useState(true);
  const [submitting, setSubmitting] = useState(false);

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!password) return;
    setSubmitting(true);
    try {
      await onSubmit(password, saveForFuture);
      setPassword("");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <form
      onSubmit={(event) => void handleSubmit(event)}
      className="rounded-[12px] border border-warning-border bg-warning-fill p-4 flex flex-col gap-3"
    >
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <p className="inline-flex items-center gap-1.5 text-sm font-semibold text-warning">
            <KeyRound className="size-4 shrink-0" />
            <span>
              {prompt.lockedNames.length === 1
                ? strings.upfrontPassword.titleOne
                : strings.upfrontPassword.titleMany(prompt.lockedNames.length)}
            </span>
          </p>
          {prompt.heldUnlockedCount > 0 && (
            <p className="mt-0.5 text-xs text-fg-secondary">
              {strings.upfrontPassword.heldUnlocked(prompt.heldUnlockedCount)}
            </p>
          )}
        </div>

        {prompt.timeoutRemainingSecs !== null && prompt.timeoutTotalSecs > 0 && (
          <span className="shrink-0 rounded-full border border-warning-border bg-surface px-2.5 py-0.5 text-xs font-medium text-warning tabular-nums">
            {strings.upfrontPassword.countdown(prompt.timeoutRemainingSecs)}
          </span>
        )}
      </div>

      <ul className="flex flex-wrap gap-1.5">
        {prompt.lockedNames.map((name, idx) => (
          <li
            key={`${prompt.lockedJobIds[idx] ?? idx}-${name}`}
            className="rounded-[4px] border border-line bg-surface px-2 py-0.5 text-xs text-fg truncate max-w-full"
            data-tooltip={name}
          >
            {name}
          </li>
        ))}
      </ul>

      {prompt.wrongAttempts > 0 && (
        <p className="text-xs text-warning">
          {strings.upfrontPassword.wrongPrompt(prompt.wrongAttempts)}
        </p>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <div className="relative flex-1 min-w-[200px]">
          <input
            type={showPassword ? "text" : "password"}
            value={password}
            onChange={(event) => setPassword(event.target.value)}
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
        <Button
          type="submit"
          variant="primary"
          size="md"
          loading={submitting}
          disabled={!password}
        >
          {strings.password.unlock}
        </Button>
        <Button variant="secondary" size="md" onClick={onSkip}>
          {strings.upfrontPassword.skip}
        </Button>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 text-xs text-fg-secondary">
        <label className="inline-flex items-center gap-2 cursor-pointer select-none">
          <input
            type="checkbox"
            checked={saveForFuture}
            onChange={(event) => setSaveForFuture(event.target.checked)}
            className="size-3.5 accent-[var(--color-accent-fill)] cursor-pointer"
          />
          <span>{strings.password.saveForFuture}</span>
        </label>
        <span className="text-fg-muted">{strings.upfrontPassword.sessionHint}</span>
      </div>
    </form>
  );
}
