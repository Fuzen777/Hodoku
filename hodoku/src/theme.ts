import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { setBackdrop } from "@fuzen/ui/tauri/react";
import type { Theme, WindowBackdrop } from "./types";

export function applyTheme(theme: Theme): void {
  document.documentElement.setAttribute("data-theme", theme);
}

export interface BackdropChoice {
  backdrop: WindowBackdrop;
  strength: number;
}

type Choices = Record<"dark" | "light", BackdropChoice>;
// Match the shared storage format while supporting Fuzen-Kit 0.10.21.
const storageKey = "fuzen-ui-backdrop";
const systemDark = window.matchMedia?.("(prefers-color-scheme: dark)");
function watchTheme(listener: () => void) {
  systemDark?.addEventListener("change", listener);
  return () => systemDark?.removeEventListener("change", listener);
}

export function loadBackdropChoices(previous: WindowBackdrop, raw: string | null): Choices {
  const fallback = { backdrop: previous, strength: 80 };
  try {
    const saved = JSON.parse(raw ?? "null") as Partial<Choices> | null;
    const choice = (value?: BackdropChoice) =>
      value && ["solid", "mica", "micaAlt", "acrylic"].includes(value.backdrop) &&
      Number.isFinite(value.strength) && value.strength >= 0 && value.strength <= 100
        ? value : fallback;
    return { dark: choice(saved?.dark), light: choice(saved?.light) };
  } catch {
    return { dark: fallback, light: fallback };
  }
}

export function useWindowBackdrop(appearance: { theme: Theme; backdrop: WindowBackdrop }, loaded: boolean) {
  const dark = useSyncExternalStore(watchTheme, () => systemDark?.matches ?? false);
  const theme = appearance.theme === "auto" ? (dark ? "dark" : "light") : appearance.theme;
  const [saved, setSaved] = useState<Choices | null>(null);
  const [raw] = useState(() => {
    try { return window.localStorage.getItem(storageKey); } catch { return null; }
  });
  const choices = useMemo(() => saved ?? loadBackdropChoices(appearance.backdrop, raw),
    [saved, appearance.backdrop, raw]);
  const choice = choices[theme];
  useEffect(() => {
    if (!loaded) return;
    try { window.localStorage.setItem(storageKey, JSON.stringify(choices)); } catch { /* Session only. */ }
    void setBackdrop(choice.backdrop, choice.strength);
  }, [loaded, choices, choice]);
  return [choice, (next: BackdropChoice) => setSaved({ ...choices, [theme]: next })] as const;
}
