import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";
import type { FileAssociationsStatus } from "@fuzen/ui/core";
import { EMPTY_FILE_ASSOCIATIONS_STATUS } from "./fileAssociations";
import type {
  AppInfo,
  BrowseArchiveResponse,
  ConflictAction,
  ContextMenuStatus,
  DirectoryListing,
  DroppedPathsInfo,
  EnqueueResult,
  FsPlace,
  OpenEntryResponse,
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
  version: "0.2.5",
  isDev: new URLSearchParams(window.location.search).has("dev"),
  portable: false,
  installStatus: "other",
  dataLocation: "appdata",
  dataFolder: "C:\\Users\\Demo\\AppData\\Local\\Hodoku",
  otherDataFolder: "D:\\Apps\\Fuzen\\Hodoku\\data",
  canUseLocalData: true,
  passwordsFile: "C:\\Users\\Demo\\AppData\\Local\\Hodoku\\archive-passwords.txt",
  backdropSupport: { mica: true, micaAlt: true, acrylic: true },
};

const DEFAULT_SETTINGS: Settings = {
  defaultPlace: "smart",
  defaultDelete: false,
  openAction: "browse",
  showWindowAfterSecs: 3,
  passwordPromptTimeoutSecs: 15,
  driveConcurrency: 0,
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
  fileAssociations: {
    enabled: null,
  },
  notifications: {
    attentionMode: "bringToFront",
    errorNotifications: true,
  },
  appearance: { theme: "auto", backdrop: "solid" },
  whatsNew: { autoOpen: true },
  updateMode: "notify",
  lastRunVersion: null,
};

const DEFAULT_CONTEXT_MENU_STATUS: ContextMenuStatus = {
  registered: false,
  ownedByThisCopy: false,
  holderPath: null,
};

const EMPTY_QUEUE: QueueSnapshot = { staged: [], jobs: [] };

export const api = {
  previewEntry: (archivePath: string, entryIndex: number, text: boolean, password?: string) =>
    invoke<ArrayBuffer>("preview_entry", { archivePath, entryIndex, text, password }),
  browseIcon: (extension: string, folder: boolean, size: number) =>
    invoke<ArrayBuffer>("browse_icon", { extension, folder, size }),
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
  async testArchives(paths: string[]): Promise<number[]> {
    return isTauri() ? invoke<number[]>("test_archives", { paths }) : [];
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
  async submitBatchPassword(password: string, saveForFuture: boolean): Promise<void> {
    if (!isTauri()) return;
    await invoke("submit_batch_password", { password, saveForFuture });
  },
  async skipBatchPasswords(): Promise<void> {
    if (!isTauri()) return;
    await invoke("skip_batch_passwords");
  },
  async touchPasswordPromptActivity(): Promise<void> {
    if (!isTauri()) return;
    await invoke("touch_password_prompt_activity");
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
  async fileAssociationsStatus(): Promise<FileAssociationsStatus> {
    if (!isTauri()) return EMPTY_FILE_ASSOCIATIONS_STATUS;
    return invoke<FileAssociationsStatus>("file_associations_status");
  },
  async reapplyFileAssociations(): Promise<void> {
    if (!isTauri()) return;
    await invoke("reapply_file_associations");
  },
  async openDefaultAppsSettings(): Promise<void> {
    if (!isTauri()) return;
    await invoke("open_default_apps_settings");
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
  async takePendingBrowse(): Promise<string | null> {
    if (!isTauri()) return null;
    return invoke<string | null>("take_pending_browse");
  },
  async inspectDroppedPaths(paths: string[]): Promise<DroppedPathsInfo> {
    if (!isTauri()) return { archivePaths: paths, unsupported: [] };
    return invoke<DroppedPathsInfo>("inspect_dropped_paths", { paths });
  },
  async browseArchive(
    path: string,
    password?: string,
    saveForFuture?: boolean,
  ): Promise<BrowseArchiveResponse> {
    if (!isTauri()) {
      throw new Error("Archive browsing requires the desktop app.");
    }
    return invoke<BrowseArchiveResponse>("browse_archive", {
      path,
      password: password ?? null,
      saveForFuture: saveForFuture ?? null,
    });
  },
  async openArchiveEntry(
    archivePath: string,
    entryIndex: number,
    password?: string,
    saveForFuture?: boolean,
  ): Promise<OpenEntryResponse> {
    if (!isTauri()) {
      throw new Error("Opening archive files requires the desktop app.");
    }
    return invoke<OpenEntryResponse>("open_archive_entry", {
      archivePath,
      entryIndex,
      password: password ?? null,
      saveForFuture: saveForFuture ?? null,
    });
  },
  async extractArchiveEntries(
    archivePath: string,
    selectedPaths: string[],
    stripPrefix: string | null,
    targetFolder: string,
  ): Promise<number> {
    if (!isTauri()) return 0;
    return invoke<number>("extract_archive_entries", {
      archivePath,
      selectedPaths,
      stripPrefix,
      targetFolder,
    });
  },
  async listBrowsePlaces(): Promise<FsPlace[]> {
    if (!isTauri()) return [];
    return invoke<FsPlace[]>("list_browse_places");
  },
  async listBrowseDirectory(path: string): Promise<DirectoryListing> {
    if (!isTauri()) {
      return { path, parent: null, entries: [] };
    }
    return invoke<DirectoryListing>("list_browse_directory", { path });
  },
  async revealInExplorer(path: string): Promise<void> {
    if (!isTauri()) return;
    await invoke("reveal_in_explorer", { path });
  },
  async openPath(path: string): Promise<void> {
    if (!isTauri()) return;
    await invoke("open_path", { path });
  },
  async openDataFolder(): Promise<void> {
    if (!isTauri()) return;
    await invoke("open_data_folder");
  },
  async moveDataLocation(toLocal: boolean): Promise<void> {
    if (!isTauri()) return;
    await invoke("move_data_location", { toLocal });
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
  async pickSingleArchive(): Promise<string | null> {
    if (!isTauri()) return null;
    const selected = await open({
      multiple: false,
      directory: false,
      title: "Choose Archive",
    });
    if (!selected || Array.isArray(selected)) return null;
    return selected;
  },
  async pickFolder(defaultPath?: string): Promise<string | null> {
    if (!isTauri()) return null;
    const selected = await open({
      multiple: false,
      directory: true,
      defaultPath,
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
  async onBrowse(handler: (archivePath: string) => void): Promise<UnlistenFn> {
    if (!isTauri()) return () => {};
    return listen<string>("hodoku://browse", (event) => handler(event.payload));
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
