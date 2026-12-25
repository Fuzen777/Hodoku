export type ActiveView = "extract" | "browse" | "settings";

export function resolveNotificationTab(targetId?: string | null): ActiveView {
  if (targetId === "browse" || targetId === "settings" || targetId === "extract") {
    return targetId;
  }
  return "extract";
}
