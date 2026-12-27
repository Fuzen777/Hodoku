export type UnpackPlace = "smart" | "archiveFolder" | "inPlace";
export type ConflictAction = "replace" | "skip" | "keepBoth";
export type Theme = "auto" | "light" | "dark";
export type WindowBackdrop = "solid" | "mica" | "micaAlt" | "acrylic";

export interface BackdropSupport {
  mica: boolean;
  micaAlt: boolean;
  acrylic: boolean;
}

export type InstallStatus = "installed" | "portable" | "orphanedInstall" | "other";
export type DataLocationKind = "local" | "appdata";
export type UpdateMode = "manual" | "notify" | "download" | "auto";

export interface AppInfo {
  version: string;
  portable: boolean;
  installStatus: InstallStatus;
  dataLocation: DataLocationKind;
  dataFolder: string;
  otherDataFolder: string;
  canUseLocalData: boolean;
  passwordsFile: string;
  backdropSupport: BackdropSupport;
}

export type ContextMenuAction =
  | "smartKeep"
  | "smartDelete"
  | "folderKeep"
  | "folderDelete"
  | "hereKeep"
  | "hereDelete";

export interface ContextMenuEntry {
  action: ContextMenuAction;
  enabled: boolean;
}

export interface ContextMenuSettings {
  enabled: boolean | null;
  useSubmenu: boolean;
  entries: ContextMenuEntry[];
}

export interface ContextMenuStatus {
  registered: boolean;
  ownedByThisCopy: boolean;
  holderPath: string | null;
}

export type OpenAction = "browse" | "stage" | "extract";

export type ExtensionGroup = "common" | "unixCompressed" | "comicsAndImages" | "rare";

export type ExtensionOwnerKind = "hodoku" | "hodokuDirect" | "other" | "unclaimed";

export interface ExtensionAssociationStatus {
  extension: string;
  group: ExtensionGroup;
  ownerKind: ExtensionOwnerKind;
  ownerLabel: string | null;
  canDirectClaim: boolean;
}

export interface FileAssociationsSettings {
  enabled: boolean | null;
  extensions?: string[] | null;
}

export interface FileAssociationsStatus {
  registered: boolean;
  ownedByThisCopy: boolean;
  holderPath: string | null;
  effectiveExtensions: string[];
  extensions: ExtensionAssociationStatus[];
}

export type AttentionMode = "notifyOnly" | "showAndFlash" | "bringToFront";

export interface NotificationSettings {
  attentionMode: AttentionMode;
  errorNotifications: boolean;
}

export interface Settings {
  defaultPlace: UnpackPlace;
  defaultDelete: boolean;
  openAction: OpenAction;
  showWindowAfterSecs: number;
  passwordPromptTimeoutSecs: number;
  driveConcurrency: number;
  contextMenu: ContextMenuSettings;
  fileAssociations: FileAssociationsSettings;
  notifications: NotificationSettings;
  appearance: {
    theme: Theme;
    backdrop: WindowBackdrop;
  };
  whatsNew: {
    autoOpen: boolean;
  };
  updateMode: UpdateMode;
  lastRunVersion: string | null;
}

export interface PasswordsPayload {
  passwords: string[];
  path: string;
}

export interface Progress {
  bytesDone: number;
  bytesTotal: number;
  filesDone: number;
  filesTotal: number;
}

export interface ConflictInfo {
  existingPath: string;
  name: string;
  incomingIsDir: boolean;
  existingIsDir: boolean;
}

export interface UnpackProblem {
  kind:
    | "needsPassword"
    | "wrongPassword"
    | "missingPart"
    | "damaged"
    | "unsupported"
    | "noRoom"
    | "write";
  tried?: number;
  part?: string;
  detail?: string;
  drive?: string;
  free?: number;
  needed?: number;
  path?: string;
}

export type JobStatus =
  | { kind: "queued" }
  | { kind: "extracting" }
  | { kind: "paused" }
  | { kind: "needsPassword"; wrongAttempts: number }
  | { kind: "needsConflict"; conflict: ConflictInfo }
  | {
      kind: "done";
      placed: string;
      files: number;
      bytes: number;
      skipped: string[];
      deleted: boolean;
      passwordUsed: boolean;
    }
  | { kind: "failed"; problem: UnpackProblem; message: string }
  | { kind: "cancelled" };

export interface JobSnapshot {
  id: number;
  name: string;
  archivePath: string;
  partsCount: number;
  format: string;
  drive: string;
  place: UnpackPlace;
  deleteAfter: boolean;
  targetFolder: string | null;
  status: JobStatus;
  progress: Progress;
  bytesPerSec: number;
  etaSeconds: number | null;
  createdMs: number;
  selectedCount?: number;
}

export interface StagedArchive {
  archivePath: string;
  name: string;
  format: string;
  partsCount: number;
  sizeBytes: number;
  folder: string;
}

export interface UpfrontPasswordPrompt {
  lockedJobIds: number[];
  lockedNames: string[];
  heldUnlockedCount: number;
  wrongAttempts: number;
  timeoutRemainingSecs: number | null;
  timeoutTotalSecs: number;
}

export interface QueueSnapshot {
  staged: StagedArchive[];
  jobs: JobSnapshot[];
  upfrontPrompt?: UpfrontPasswordPrompt | null;
}

export interface StageResult {
  added: number;
  unsupported: string[];
}

export interface EnqueueResult {
  jobIds: number[];
  unsupported: string[];
}

export interface ArchiveEntry {
  index: number;
  path: string;
  size: number;
  isDir: boolean;
  isSymlink: boolean;
  encrypted: boolean;
  packedSize?: number;
  modifiedMs?: number;
  method?: string;
  crc?: string;
}

export type FsPlaceKind = "quickAccess" | "drive";

export interface FsPlace {
  label: string;
  path: string;
  kind: FsPlaceKind;
}

export type FsEntryKind = "folder" | "archive";

export interface FsEntry {
  name: string;
  path: string;
  kind: FsEntryKind;
  format?: string;
  partsCount: number;
  sizeBytes?: number;
  modifiedMs?: number;
}

export interface DirectoryListing {
  path: string;
  parent: string | null;
  entries: FsEntry[];
}

export interface BrowseArchiveInfo {
  archivePath: string;
  name: string;
  stem: string;
  format: string;
  folder: string;
  partsCount: number;
  sizeBytes: number;
  hasEncrypted: boolean;
  unlocked: boolean;
  totalFiles: number;
  totalBytes: number;
  entries: ArchiveEntry[];
  missingPart?: string;
}

export type BrowseArchiveResponse =
  | ({ kind: "opened" } & BrowseArchiveInfo)
  | {
      kind: "locked";
      archivePath: string;
      name: string;
      format: string;
      folder: string;
      partsCount: number;
      sizeBytes: number;
      tried: number;
      wrongAttempt: boolean;
    };

export type OpenEntryResponse =
  | { kind: "opened"; path: string; unlocked: boolean }
  | { kind: "nestedArchive"; path: string; unlocked: boolean }
  | { kind: "needsPassword"; wrongAttempt: boolean };

export interface DroppedPathsInfo {
  archivePaths: string[];
  unsupported: string[];
}
