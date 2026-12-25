import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { AlertCircle, AlertTriangle, CheckCircle2, Info, X } from "lucide-react";
import { ToastContext, type ToastInput, type ToastTone } from "./toast";

interface ToastEntry extends ToastInput {
  id: number;
}

const TONE_ICON = {
  info: Info,
  success: CheckCircle2,
  warning: AlertTriangle,
  error: AlertCircle,
} as const;

const TONE_CLASSES: Record<ToastTone, string> = {
  info: "bg-surface border-line",
  success: "bg-surface border-line",
  warning: "bg-warning-fill border-warning-border",
  error: "bg-danger-fill border-danger-border",
};

const TONE_ICON_COLOR: Record<ToastTone, string> = {
  info: "text-progress-fill",
  success: "text-success",
  warning: "text-warning",
  error: "text-danger",
};

export function ToastProvider({ children }: { children: ReactNode }) {
  const [toasts, setToasts] = useState<ToastEntry[]>([]);
  const [paused, setPaused] = useState(false);
  const nextId = useRef(1);

  const dismiss = useCallback((id: number) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const show = useCallback((input: ToastInput) => {
    const id = nextId.current++;
    setToasts((prev) => [...prev.slice(-4), { ...input, id }]);
    return id;
  }, []);

  useEffect(() => {
    if (paused || toasts.length === 0) return;
    const timers = toasts
      .filter((t) => t.ttlMs !== null)
      .map((t) => window.setTimeout(() => dismiss(t.id), t.ttlMs ?? 5000));
    return () => {
      for (const timer of timers) window.clearTimeout(timer);
    };
  }, [toasts, paused, dismiss]);

  const value = useMemo(() => ({ show, dismiss }), [show, dismiss]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      <div
        className="pointer-events-none fixed bottom-4 right-4 z-50 flex w-[min(24rem,calc(100vw-2rem))] flex-col gap-2"
        aria-live="polite"
        onMouseEnter={() => setPaused(true)}
        onMouseLeave={() => setPaused(false)}
      >
        {toasts.map((toast) => {
          const Icon = TONE_ICON[toast.tone];
          return (
            <div
              key={toast.id}
              role={toast.tone === "error" ? "alert" : "status"}
              onClick={() => dismiss(toast.id)}
              className={`pointer-events-auto flex items-start gap-2.5 rounded-[12px] border px-3 py-2.5 shadow-lg cursor-pointer ${TONE_CLASSES[toast.tone]}`}
            >
              <Icon className={`mt-0.5 size-[15px] shrink-0 ${TONE_ICON_COLOR[toast.tone]}`} />
              <div className="min-w-0 flex-1">
                <p className="text-[13px] font-medium text-fg break-words">{toast.title}</p>
                {toast.message && (
                  <p className="mt-0.5 text-xs text-fg-secondary break-words">{toast.message}</p>
                )}
              </div>
              <button
                type="button"
                aria-label="Dismiss"
                data-tooltip="Dismiss"
                onClick={(event) => {
                  event.stopPropagation();
                  dismiss(toast.id);
                }}
                className="inline-flex size-5 shrink-0 items-center justify-center rounded-[4px] text-fg-muted hover:text-fg cursor-pointer"
              >
                <X className="size-3.5" />
              </button>
            </div>
          );
        })}
      </div>
    </ToastContext.Provider>
  );
}
