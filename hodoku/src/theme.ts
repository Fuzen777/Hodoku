import type { Theme, WindowBackdrop } from "./types";

export function applyTheme(theme: Theme): void {
  document.documentElement.setAttribute("data-theme", theme);
}

export function applyBackdrop(backdrop: WindowBackdrop): void {
  document.documentElement.setAttribute("data-backdrop", backdrop);
}
