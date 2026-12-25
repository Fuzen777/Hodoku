import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import type {
  AppInfo,
  ConflictAction,
  ContextMenuStatus,
  EnqueueResult,
  PasswordsPayload,
  QueueSnapshot,
  Settings,
  StageResult,
  UnpackPlace,
} from "./types";

export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const DEFAULT_APP_INFO: AppInfo = {
  version: "0.1.13",
  portable: false,
  dataFolder: "C:\\Users\\Demo\\AppData\\Local\\Hodoku",
  passwordsFile: "C:\\Users\\Demo\\AppData\\Local\\Hodoku\\archive-passwords.txt",
  backdropSupport: { mica: true, micaAlt: true, acrylic: true },
};

const DEFAULT_SETTINGS: Settings = {
  defaultPlace: "smart",
  defaultDelete: false,
  showWindowAfterSecs: 3,
  contextMenu: {
    enabled: null,
    useSubmenu: true,
    entries: [
      { action: "smartKeep", enabled: true },
      { action: "folderKeep", enabled: true },
      { action: "hereKeep", enabled: true },
      { action: "smartDelete", enabled: true },
      { action: "folderDelete", enabled: true },
      { action: "hereDelete", enabled: true },
    ],
  },
  notifications: {
    attentionMode: "bringToFront",
    errorNotifications: true,
  },
  appearance: { theme: "auto", backdrop: "solid" },
  whatsNew: { autoOpen: true },
  lastRunVersion: null,
};

const DEFAULT_CONTEXT_MENU_STATUS: ContextMenuStatus = {
  registered: false,
  ownedByThisCopy: false,
  holderPath: null,
};

const EMPTY_QUEUE: QueueSnapshot = { staged: [], jobs: [] };

export const api = {
  async appInfo(): Promise<AppInfo> {
    if (!isTauri()) return DEFAULT_APP_INFO;
    return invoke<AppInfo>("app_info");
  },
  async uiReady(): Promise<void> {
    if (!isTauri()) return;
    await invoke("ui_ready");
  },
  async markInteracted(): Promise<void> {
    if (!isTauri()) return;
    await invoke("mark_interacted");
  },
  async queueSnapshot(): Promise<QueueSnapshot> {
    if (!isTauri()) return EMPTY_QUEUE;
    return invoke<QueueSnapshot>("queue_snapshot");
  },
  async stageArchives(paths: string[]): Promise<StageResult> {
    if (!isTauri()) return { added: 0, unsupported: [] };
    return invoke<StageResult>("stage_archives", { paths });
  },
  async removeStaged(archivePath: string): Promise<void> {
    if (!isTauri()) return;
    await invoke("remove_staged", { archivePath });
  },
  async clearStaged(): Promise<void> {
    if (!isTauri()) return;
    await invoke("clear_staged");
  },
  async extractStaged(
    place: UnpackPlace,
    deleteAfter: boolean,
    targetFolder: string | null,
  ): Promise<number[]> {
    if (!isTauri()) return [];
    return invoke<number[]>("extract_staged", { place, deleteAfter, targetFolder });
  },
  async enqueueArchives(
    paths: string[],
    place: UnpackPlace,
    deleteAfter: boolean,
    targetFolder: string | null,
  ): Promise<EnqueueResult> {
    if (!isTauri()) return { jobIds: [], unsupported: [] };
    return invoke<EnqueueResult>("enqueue_archives", {
      paths,
      place,
      deleteAfter,
      targetFolder,
    });
  },
  async pauseJob(jobId: number): Promise<void> {
    if (!isTauri()) return;
    await invoke("pause_job", { jobId });
  },
  async resumeJob(jobId: number): Promise<void> {
    if (!isTauri()) return;
    await invoke("resume_job", { jobId });
  },
  async pauseAll(): Promise<void> {
    if (!isTauri()) return;
    await invoke("pause_all");
  },
  async resumeAll(): Promise<void> {
    if (!isTauri()) return;
    await invoke("resume_all");
  },
  async cancelJob(jobId: number): Promise<void> {
    if (!isTauri()) return;
    await invoke("cancel_job", { jobId });
  },
  async retryJob(jobId: number): Promise<void> {
    if (!isTauri()) return;
    await invoke("retry_job", { jobId });
  },
  async removeJob(jobId: number): Promise<void> {
    if (!isTauri()) return;
    await invoke("remove_job", { jobId });
  },
  async clearFinished(): Promise<void> {
    if (!isTauri()) return;
    await invoke("clear_finished");
  },
  async submitPassword(jobId: number, password: string, saveForFuture: boolean): Promise<void> {
    if (!isTauri()) return;
    await invoke("submit_password", { jobId, password, saveForFuture });
  },
  async resolveConflict(
    jobId: number,
    action: ConflictAction | null,
    applyToAll: boolean,
  ): Promise<void> {
    if (!isTauri()) return;
    await invoke("resolve_conflict", { jobId, action, applyToAll });
  },
  async getSettings(): Promise<Settings> {
    if (!isTauri()) return DEFAULT_SETTINGS;
    return invoke<Settings>("get_settings");
  },
  async contextMenuStatus(): Promise<ContextMenuStatus> {
    if (!isTauri()) return DEFAULT_CONTEXT_MENU_STATUS;
    return invoke<ContextMenuStatus>("context_menu_status");
  },
  async saveSettings(settings: Settings): Promise<Settings> {
    if (!isTauri()) return settings;
    return invoke<Settings>("save_settings", { settings });
  },
  async getPasswords(): Promise<PasswordsPayload> {
    if (!isTauri()) return { passwords: [], path: DEFAULT_APP_INFO.passwordsFile };
    return invoke<PasswordsPayload>("get_passwords");
  },
  async savePasswords(baseSnapshot: string[], text: string): Promise<PasswordsPayload> {
    if (!isTauri()) {
      return {
        passwords: text
          .split(/\r?\n/)
          .filter((line) => line.trim().length > 0),
        path: DEFAULT_APP_INFO.passwordsFile,
      };
    }
    return invoke<PasswordsPayload>("save_passwords", { baseSnapshot, text });
  },
  async openPath(path: string): Promise<void> {
    if (!isTauri()) return;
    await invoke("open_path", { path });
  },
  async openDataFolder(): Promise<void> {
    if (!isTauri()) return;
    await invoke("open_data_folder");
  },
  async openPasswordsFolder(): Promise<void> {
    if (!isTauri()) return;
    await invoke("open_passwords_folder");
  },
  async pickArchives(): Promise<string[]> {
    if (!isTauri()) return [];
    const selected = await open({
      multiple: true,
      directory: false,
      title: "Choose Archives",
    });
    if (!selected) return [];
    return Array.isArray(selected) ? selected : [selected];
  },
  async pickFolder(): Promise<string | null> {
    if (!isTauri()) return null;
    const selected = await open({
      multiple: false,
      directory: true,
      title: "Choose Output Folder",
    });
    if (!selected || Array.isArray(selected)) return null;
    return selected;
  },
  async onQueue(handler: (snapshot: QueueSnapshot) => void): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return listen<QueueSnapshot>("hodoku://queue", (event) => handler(event.payload));
  },
  async onNav(handler: (view: string) => void): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return listen<string>("hodoku://nav", (event) => handler(event.payload));
  },
  async onDragDrop(
    handler: (event: { type: "enter" | "over" | "drop" | "leave"; paths?: string[] }) => void,
  ): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return getCurrentWebview().onDragDropEvent((event) => {
      const payload = event.payload;
      if (payload.type === "drop") {
        handler({ type: "drop", paths: payload.paths });
      } else if (payload.type === "enter") {
        handler({ type: "enter", paths: payload.paths });
      } else if (payload.type === "over") {
        handler({ type: "over" });
      } else {
        handler({ type: "leave" });
      }
    });
  },
};
