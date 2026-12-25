import { createContext, useContext } from "react";

export type ToastTone = "info" | "success" | "warning" | "error";

export interface ToastInput {
  tone: ToastTone;
  title: string;
  message?: string;
  ttlMs?: number | null;
}

export interface ToastContextValue {
  show: (input: ToastInput) => number;
  dismiss: (id: number) => void;
}

export const ToastContext = createContext<ToastContextValue | null>(null);

export function useToast(): ToastContextValue {
  const ctx = useContext(ToastContext);
  if (!ctx) {
    throw new Error("useToast must be used within a ToastProvider.");
  }
  return ctx;
}
