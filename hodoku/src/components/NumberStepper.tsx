import { Minus, Plus } from "lucide-react";
import { strings } from "../strings";

export interface NumberStepperProps {
  id?: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  unit?: string;
  onChange: (next: number) => void;
}

export function NumberStepper({
  id,
  value,
  min,
  max,
  step = 1,
  unit,
  onChange,
}: NumberStepperProps) {
  const clamp = (n: number) => {
    if (!Number.isFinite(n)) return min;
    const rounded = Math.round(n * 10) / 10;
    return Math.min(max, Math.max(min, rounded));
  };

  return (
    <div className="inline-flex h-8 items-center rounded-[8px] border border-line bg-control overflow-hidden focus-within:border-progress-fill">
      <button
        type="button"
        disabled={value <= min}
        aria-label={strings.settings.decrease}
        data-tooltip={strings.settings.decrease}
        onClick={() => onChange(clamp(value - step))}
        className="inline-flex h-full w-8 items-center justify-center text-fg-secondary hover:text-fg hover:bg-control-hover disabled:opacity-30 disabled:cursor-not-allowed cursor-pointer"
      >
        <Minus className="size-3.5" />
      </button>
      <div className="inline-flex items-center px-1">
        <input
          id={id}
          type="number"
          inputMode="decimal"
          min={min}
          max={max}
          step={step}
          value={value}
          onChange={(event) => {
            const parsed = Number.parseFloat(event.target.value);
            if (!Number.isNaN(parsed)) {
              onChange(clamp(parsed));
            }
          }}
          className="w-11 bg-transparent text-center text-sm text-fg tabular-nums outline-none"
        />
        {unit && <span className="pr-1 text-xs text-fg-muted">{unit}</span>}
      </div>
      <button
        type="button"
        disabled={value >= max}
        aria-label={strings.settings.increase}
        data-tooltip={strings.settings.increase}
        onClick={() => onChange(clamp(value + step))}
        className="inline-flex h-full w-8 items-center justify-center text-fg-secondary hover:text-fg hover:bg-control-hover disabled:opacity-30 disabled:cursor-not-allowed cursor-pointer"
      >
        <Plus className="size-3.5" />
      </button>
    </div>
  );
}
