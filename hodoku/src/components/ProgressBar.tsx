export interface ProgressBarProps {
  /** Progress between 0 and 1, or `null` for an indeterminate sliding bar. */
  value: number | null;
  ariaLabel?: string;
}

export function ProgressBar({ value, ariaLabel = "Progress" }: ProgressBarProps) {
  const clamped = value === null ? null : Math.min(1, Math.max(0, value));
  return (
    <div
      role="progressbar"
      aria-label={ariaLabel}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={clamped === null ? undefined : Math.round(clamped * 100)}
      className="h-1 w-full overflow-hidden rounded-full bg-line"
    >
      {clamped === null ? (
        <div className="h-full w-1/3 rounded-full bg-progress-fill motion-safe:animate-indeterminate" />
      ) : (
        <div
          className="h-full rounded-full bg-progress-fill transition-[width] duration-150 ease-out"
          style={{ width: `${clamped * 100}%` }}
        />
      )}
    </div>
  );
}
