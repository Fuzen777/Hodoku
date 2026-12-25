export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  tooltip?: string;
  disabled?: boolean;
}

export interface SegmentedControlProps<T extends string> {
  options: readonly SegmentOption<T>[];
  value: T;
  onChange: (next: T) => void;
  ariaLabel: string;
  size?: "sm" | "md";
}

export function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  ariaLabel,
  size = "md",
}: SegmentedControlProps<T>) {
  const heightClass = size === "sm" ? "h-7 text-xs" : "h-8 text-sm";
  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className="inline-flex items-center gap-0.5 rounded-[8px] border border-line bg-control p-0.5"
    >
      {options.map((option) => {
        const selected = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            disabled={option.disabled}
            aria-pressed={selected}
            data-tooltip={option.tooltip}
            onClick={() => onChange(option.value)}
            className={`${heightClass} px-2.5 rounded-[6px] font-medium transition-colors cursor-pointer select-none focus-visible:outline-2 focus-visible:outline-accent-fill focus-visible:outline-offset-1 disabled:opacity-40 disabled:cursor-not-allowed ${
              selected
                ? "bg-active-fill text-fg border border-progress-fill"
                : "text-fg-secondary border border-transparent hover:text-fg hover:bg-control-hover"
            }`}
          >
            {option.label}
          </button>
        );
      })}
    </div>
  );
}
