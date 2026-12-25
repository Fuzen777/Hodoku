import type { ButtonHTMLAttributes, ReactNode } from "react";
import { Loader2 } from "lucide-react";

export type ButtonVariant = "primary" | "secondary" | "ghost" | "danger";
export type ButtonSize = "sm" | "md";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  loading?: boolean;
  children: ReactNode;
}

const VARIANT_CLASSES: Record<ButtonVariant, string> = {
  primary:
    "bg-accent-fill text-on-accent border border-transparent hover:bg-accent-fill-hover",
  secondary:
    "bg-control text-fg-secondary border border-line hover:text-fg hover:border-progress-fill hover:bg-control-hover",
  ghost:
    "bg-transparent text-fg-secondary border border-transparent hover:text-fg hover:bg-control",
  danger:
    "bg-danger-fill text-danger border border-danger-border hover:bg-danger-fill-hover",
};

const SIZE_CLASSES: Record<ButtonSize, string> = {
  sm: "h-7 px-2.5 text-xs rounded-[4px] gap-1.5",
  md: "h-8 px-3 text-sm rounded-[8px] gap-2",
};

export function Button({
  variant = "secondary",
  size = "md",
  loading = false,
  disabled = false,
  className = "",
  type = "button",
  children,
  ...rest
}: ButtonProps) {
  return (
    <button
      type={type}
      disabled={disabled || loading}
      className={`relative inline-flex items-center justify-center font-medium transition-colors select-none cursor-pointer focus-visible:outline-2 focus-visible:outline-accent-fill focus-visible:outline-offset-2 disabled:opacity-50 disabled:cursor-not-allowed ${VARIANT_CLASSES[variant]} ${SIZE_CLASSES[size]} ${className}`}
      {...rest}
    >
      <span className={`inline-flex items-center gap-1.5 ${loading ? "invisible" : ""}`}>
        {children}
      </span>
      {loading && (
        <span className="absolute inset-0 inline-flex items-center justify-center">
          <Loader2 className="size-3.5 animate-spin" />
        </span>
      )}
    </button>
  );
}
