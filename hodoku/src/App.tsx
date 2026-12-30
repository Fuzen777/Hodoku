import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  FolderPlus,
  FolderSearch,
  Settings as SettingsIcon,
  Upload,
} from "lucide-react";
import { attachTooltipHost, type FileAssociationsStatus } from "@fuzen/ui/core";
import {
  ContextMenuProvider,
  TitleBarUpdateButton,
  ToastProvider,
  WhatsNewModal,
  useToast,
} from "@fuzen/ui/react";
import {
  ThemeButton,
  TitleBar,
  useFuzenUpdater,
  watchOpenedNotifications,
} from "@fuzen/ui/tauri/react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, isTauri } from "./api";
import { resolveNotificationTab, type ActiveView } from "./notificationRouting";
import { ArchiveBrowser, type BrowseTarget } from "./components/ArchiveBrowser";
import { Button } from "./components/Button";
import { QueueSection } from "./components/QueueSection";
import { SettingsView } from "./components/SettingsView";
import { StagedPanel } from "./components/StagedPanel";
import { UpfrontPasswordCard } from "./components/UpfrontPasswordCard";
import { EMPTY_FILE_ASSOCIATIONS_STATUS } from "./fileAssociations";
import { strings } from "./strings";
import { applyTheme, useWindowBackdrop } from "./theme";
import {
  hasUnseenChangelog,
  loadHodokuChangelog,
  resolvePostUpdateReleases,
} from "./whatsNew";
import type {
  AppInfo,
  ConflictAction,
  ContextMenuStatus,
  QueueSnapshot,
  Settings,
  Theme,
  UnpackPlace,
} from "./types";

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

const EMPTY_CONTEXT_MENU_STATUS: ContextMenuStatus = {
  registered: false,
  ownedByThisCopy: false,
  holderPath: null,
};

function HodokuApp() {
  const toast = useToast();
  const [view, setView] = useState<ActiveView>("extract");
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [settings, setSettings] = useState<Settings>(DEFAULT_SETTINGS);
  const [contextMenuStatus, setContextMenuStatus] =
    useState<ContextMenuStatus>(EMPTY_CONTEXT_MENU_STATUS);
  const [fileAssociationsStatus, setFileAssociationsStatus] =
    useState<FileAssociationsStatus>(EMPTY_FILE_ASSOCIATIONS_STATUS);
  const [passwordsBase, setPasswordsBase] = useState<string[]>([]);
  const passwordsBaseRef = useRef<string[]>([]);
  const lastPersistedPasswordsRef = useRef<string[]>([]);
  const passwordSaveChainRef = useRef<Promise<void>>(Promise.resolve());
  const [passwordsPath, setPasswordsPath] = useState("");
  const [queue, setQueue] = useState<QueueSnapshot>({ staged: [], jobs: [] });
  const stagedRef = useRef<QueueSnapshot["staged"]>([]);
  const [browseTarget, setBrowseTarget] = useState<BrowseTarget | null>(null);
  const browseSeqRef = useRef(0);
  const [dragging, setDragging] = useState(false);
  const allReleases = useMemo(() => loadHodokuChangelog(), []);
  const [whatsNewModalMode, setWhatsNewModalMode] = useState<"post-update" | "history" | null>(
    null,
  );
  const [postUpdatePreviousVersion, setPostUpdatePreviousVersion] = useState<string | null>(null);
  const [updatedFromVersion, setUpdatedFromVersion] = useState<string | null>(null);
  const [settingsLoaded, setSettingsLoaded] = useState(false);
  const [backdropChoice, saveBackdrop] = useWindowBackdrop(settings.appearance, settingsLoaded);
  const checkedPostUpdateRef = useRef(false);
  const handledUpdatedFromRef = useRef<string | null>(null);
  const [dataMoveError, setDataMoveError] = useState<string | null>(null);
  const settingsRef = useRef<Settings>(DEFAULT_SETTINGS);
  const appInfoRef = useRef<AppInfo | null>(null);

  useEffect(() => {
    settingsRef.current = settings;
  }, [settings]);

  useEffect(() => {
    appInfoRef.current = appInfo;
  }, [appInfo]);

  const markChangelogSeen = useCallback(() => {
    const version = appInfoRef.current?.version;
    if (!version || settingsRef.current.lastRunVersion === version) return;
    const next = { ...settingsRef.current, lastRunVersion: version };
    settingsRef.current = next;
    setSettings(next);
    void api
      .saveSettings(next)
      .then((saved) => {
        settingsRef.current = saved;
        setSettings(saved);
      })
      .catch(() => {
        // Ignore silent lastRunVersion persistence errors.
      });
  }, []);

  const openWhatsNew = useCallback(() => {
    const version = appInfoRef.current?.version;
    const previousVersion = settingsRef.current.lastRunVersion ?? updatedFromVersion;
    if (version && previousVersion) {
      const unseen = resolvePostUpdateReleases(allReleases, previousVersion, version);
      if (unseen.length > 0) {
        setPostUpdatePreviousVersion(previousVersion);
        setWhatsNewModalMode("post-update");
        return;
      }
    }
    setWhatsNewModalMode("history");
  }, [allReleases, updatedFromVersion]);

  const updater = useFuzenUpdater({
    onReadyToast: (item) => toast.show(item),
    onResultToast: (item, result) => {
      if (result.outcome === "updated") {
        setUpdatedFromVersion(result.fromVersion);
        if (settingsRef.current.whatsNew.autoOpen && allReleases.length > 0) return;
      }
      toast.show(item);
    },
    onOpenWhatsNew: openWhatsNew,
    onPersistMode: async (mode) => {
      const next = { ...settingsRef.current, updateMode: mode };
      setSettings(next);
      settingsRef.current = next;
      try {
        const saved = await api.saveSettings(next);
        setSettings(saved);
        settingsRef.current = saved;
      } catch {
        toast.show({ tone: "error", title: strings.settings.saveErrorToast });
      }
    },
  });

  useEffect(() => {
    if (!appInfo || !settingsLoaded) return;
    const currentVersion = appInfo.version;

    // Handle an explicit post-update handoff from the updater plugin (even if lastRunVersion was null on 0.1.x).
    if (updatedFromVersion && handledUpdatedFromRef.current !== updatedFromVersion) {
      handledUpdatedFromRef.current = updatedFromVersion;
      const unseen = resolvePostUpdateReleases(allReleases, updatedFromVersion, currentVersion);
      if (unseen.length > 0 && settingsRef.current.whatsNew.autoOpen) {
        const showPostUpdate = () => {
          setPostUpdatePreviousVersion(updatedFromVersion);
          setWhatsNewModalMode("post-update");
        };
        if (updater.shouldDeferWhatsNew && !document.hasFocus()) {
          const onFocus = () => {
            window.removeEventListener("focus", onFocus);
            showPostUpdate();
          };
          window.addEventListener("focus", onFocus);
          return () => window.removeEventListener("focus", onFocus);
        }
        queueMicrotask(showPostUpdate);
        return;
      }
    }

    if (checkedPostUpdateRef.current) return;
    checkedPostUpdateRef.current = true;
    const lastRunVersion = settings.lastRunVersion;
    if (!lastRunVersion) {
      // Fresh install: record the current version quietly without popping up What's New.
      queueMicrotask(markChangelogSeen);
      return;
    }
    const unseen = resolvePostUpdateReleases(allReleases, lastRunVersion, currentVersion);
    if (unseen.length === 0 || !settings.whatsNew.autoOpen) return;

    const showPostUpdate = () => {
      setPostUpdatePreviousVersion(lastRunVersion);
      setWhatsNewModalMode("post-update");
    };
    if (updater.shouldDeferWhatsNew && !document.hasFocus()) {
      const onFocus = () => {
        window.removeEventListener("focus", onFocus);
        showPostUpdate();
      };
      window.addEventListener("focus", onFocus);
      return () => window.removeEventListener("focus", onFocus);
    }
    queueMicrotask(showPostUpdate);
  }, [
    allReleases,
    appInfo,
    markChangelogSeen,
    settings.lastRunVersion,
    settings.whatsNew.autoOpen,
    settingsLoaded,
    updatedFromVersion,
    updater.shouldDeferWhatsNew,
  ]);

  const hasUnseenUpdates = useMemo(() => {
    if (!appInfo) return false;
    const previousVersion = settings.lastRunVersion ?? updatedFromVersion;
    return hasUnseenChangelog(allReleases, previousVersion, appInfo.version);
  }, [allReleases, appInfo, settings.lastRunVersion, updatedFromVersion]);

  const postUpdateReleases = useMemo(() => {
    if (!appInfo) return [];
    return resolvePostUpdateReleases(allReleases, postUpdatePreviousVersion, appInfo.version);
  }, [allReleases, appInfo, postUpdatePreviousVersion]);

  const handleMoveData = useCallback(async (toLocal: boolean) => {
    setDataMoveError(null);
    try {
      await api.moveDataLocation(toLocal);
    } catch (error) {
      setDataMoveError(error instanceof Error ? error.message : String(error));
    }
  }, []);

  const openInBrowser = useCallback((archivePath: string) => {
    browseSeqRef.current += 1;
    setBrowseTarget({ path: archivePath, seq: browseSeqRef.current });
    setView("browse");
  }, []);

  const refreshFileAssociations = useCallback(() => {
    void api.fileAssociationsStatus().then((nextStatus) => {
      setFileAssociationsStatus(nextStatus);
    });
  }, []);

  useEffect(() => {
    if (view !== "settings") return;
    refreshFileAssociations();
    const onFocus = () => {
      refreshFileAssociations();
    };
    window.addEventListener("focus", onFocus);
    return () => {
      window.removeEventListener("focus", onFocus);
    };
  }, [view, refreshFileAssociations]);

  const reportUnsupported = useCallback(
    (count: number) => {
      if (count > 0) {
        toast.show({
          tone: "warning",
          title: strings.queue.unsupportedToast(count),
        });
      }
    },
    [toast],
  );
  const reportUnsupportedRef = useRef(reportUnsupported);
  useEffect(() => {
    reportUnsupportedRef.current = reportUnsupported;
  }, [reportUnsupported]);

  useEffect(() => {
    const detach = attachTooltipHost();
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.ctrlKey && event.key === ",") {
        event.preventDefault();
        setView("settings");
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => {
      detach();
      document.removeEventListener("keydown", onKeyDown);
    };
  }, []);

  const hasUpfrontPrompt = queue.upfrontPrompt != null;
  const lastActivityPingRef = useRef(0);

  useEffect(() => {
    if (!hasUpfrontPrompt) return;
    const ping = () => {
      const now = Date.now();
      if (now - lastActivityPingRef.current < 1_000) return;
      lastActivityPingRef.current = now;
      void api.touchPasswordPromptActivity();
    };
    window.addEventListener("keydown", ping);
    window.addEventListener("mousemove", ping);
    window.addEventListener("mousedown", ping);
    window.addEventListener("focus", ping);
    return () => {
      window.removeEventListener("keydown", ping);
      window.removeEventListener("mousemove", ping);
      window.removeEventListener("mousedown", ping);
      window.removeEventListener("focus", ping);
    };
  }, [hasUpfrontPrompt]);

  useEffect(() => {
    let mounted = true;
    let receivedQueue = false;
    const acceptQueue = (snapshot: QueueSnapshot) => {
      const previous = stagedRef.current;
      stagedRef.current = snapshot.staged;
      setQueue(snapshot);
      if (previous.length === snapshot.staged.length &&
          previous.every((item, index) => item.archivePath === snapshot.staged[index].archivePath)) return;
      const existing = new Set(previous.map((item) => item.archivePath));
      const added = snapshot.staged.filter((item) => !existing.has(item.archivePath));
      if (added.length === 0) return;
      const first = added[0];
      setBrowseTarget({
        seq: ++browseSeqRef.current,
        path: added.length === 1 ? first.archivePath : first.folder,
        selectedArchives: added.length > 1 ? added.map((item) => item.archivePath) : undefined,
      });
    };
    const init = async () => {
      const [
        info,
        loadedSettings,
        loadedPasswords,
        snapshot,
        menuStatus,
        assocStatus,
        pendingBrowse,
      ] = await Promise.all([
        api.appInfo(),
        api.getSettings(),
        api.getPasswords(),
        api.queueSnapshot(),
        api.contextMenuStatus(),
        api.fileAssociationsStatus(),
        api.takePendingBrowse(),
      ]);
      if (!mounted) return;
      setAppInfo(info);
      appInfoRef.current = info;
      setSettings(loadedSettings);
      settingsRef.current = loadedSettings;
      setSettingsLoaded(true);
      setContextMenuStatus(menuStatus);
      setFileAssociationsStatus(assocStatus);
      applyTheme(loadedSettings.appearance.theme);
      passwordsBaseRef.current = loadedPasswords.passwords;
      lastPersistedPasswordsRef.current = loadedPasswords.passwords;
      setPasswordsBase(loadedPasswords.passwords);
      setPasswordsPath(loadedPasswords.path);
      if (!receivedQueue) acceptQueue(snapshot);
      if (pendingBrowse) {
        openInBrowser(pendingBrowse);
      }
      requestAnimationFrame(() => {
        void api.uiReady();
      });
    };
    void init();

    const unlistenQueue = api.onQueue((snapshot) => {
      if (mounted) {
        receivedQueue = true;
        acceptQueue(snapshot);
      }
    });
    const unlistenNav = api.onNav((next) => {
      if (mounted && (next === "extract" || next === "browse" || next === "settings")) {
        setView(next);
      }
    });
    const unlistenBrowse = api.onBrowse((archivePath) => {
      if (mounted && archivePath) {
        openInBrowser(archivePath);
      }
    });
    const unlistenOpened = isTauri()
      ? watchOpenedNotifications((target) => {
          if (!mounted) return;
          void api.markInteracted();
          setView(resolveNotificationTab(target?.id));
        })
      : () => {};
    const unlistenDrop = api.onDragDrop((event) => {
      if (!mounted) return;
      if (event.type === "enter" || event.type === "over") {
        setDragging(true);
      } else if (event.type === "leave") {
        setDragging(false);
      } else if (event.type === "drop") {
        setDragging(false);
        const paths = event.paths ?? [];
        if (paths.length === 0) return;
        void api.markInteracted();
        void api.inspectDroppedPaths(paths).then((info) => {
          reportUnsupportedRef.current(info.unsupported.length);
          if (info.archivePaths.length === 1 && stagedRef.current.length === 0) {
            openInBrowser(info.archivePaths[0]);
            return;
          }
          if (info.archivePaths.length > 0) {
            void api.stageArchives(paths).then(() => {
              setView("extract");
            });
          }
        });
      }
    });

    return () => {
      mounted = false;
      void unlistenQueue.then((fn) => fn());
      void unlistenNav.then((fn) => fn());
      void unlistenBrowse.then((fn) => fn());
      unlistenOpened();
      void unlistenDrop.then((fn) => fn());
    };
  }, [openInBrowser]);

  const handleSaveSettings = async (next: Settings) => {
    const previous = settings;
    setSettings(next);
    applyTheme(next.appearance.theme);
    try {
      const saved = await api.saveSettings(next);
      setSettings(saved);
      if (saved.contextMenu !== previous.contextMenu) {
        setContextMenuStatus(await api.contextMenuStatus());
      }
      if (
        JSON.stringify(saved.fileAssociations) !== JSON.stringify(previous.fileAssociations)
      ) {
        setFileAssociationsStatus(await api.fileAssociationsStatus());
      }
    } catch {
      setSettings(previous);
      applyTheme(previous.appearance.theme);
      toast.show({ tone: "error", title: strings.settings.saveErrorToast });
    }
  };

  const handleThemeButton = (theme: Theme) => {
    void handleSaveSettings({
      ...settings,
      appearance: { ...settings.appearance, theme },
    });
  };

  const handleSavePasswords = async (next: string[]): Promise<boolean> => {
    const previousUi = passwordsBaseRef.current;
    passwordsBaseRef.current = next;
    setPasswordsBase(next);

    let succeeded = false;
    const task = passwordSaveChainRef.current.then(async () => {
      try {
        const updated = await api.savePasswords(
          lastPersistedPasswordsRef.current,
          next.join("\n"),
        );
        lastPersistedPasswordsRef.current = updated.passwords;
        passwordsBaseRef.current = updated.passwords;
        setPasswordsBase(updated.passwords);
        setPasswordsPath(updated.path);
        succeeded = true;
      } catch {
        passwordsBaseRef.current = previousUi;
        setPasswordsBase(previousUi);
        toast.show({ tone: "error", title: strings.settings.passwordsSaveError });
      }
    });
    passwordSaveChainRef.current = task;
    await task;
    return succeeded;
  };

  const testArchives = (paths: string[]) => {
    void api.testArchives(paths).then(() => setView("extract")).catch((error) =>
      toast.show({ tone: "error", title: String(error) }));
  };

  const handleAddArchives = async () => {
    const chosen = await api.pickArchives();
    if (chosen.length === 0) return;
    const info = await api.inspectDroppedPaths(chosen);
    reportUnsupported(info.unsupported.length);
    if (info.archivePaths.length === 1 && stagedRef.current.length === 0) {
      openInBrowser(info.archivePaths[0]);
      return;
    }
    if (info.archivePaths.length > 0) {
      await api.stageArchives(chosen);
      setView("extract");
    }
  };

  const handleExtractSelected = async (
    archivePath: string,
    selectedPaths: string[],
    stripPrefix: string | null,
    targetFolder: string,
  ) => {
    const jobId = await api.extractArchiveEntries(
      archivePath,
      selectedPaths,
      stripPrefix,
      targetFolder,
    );
    setView("extract");
    return jobId;
  };

  const handleExtractAllFromBrowser = async (
    archivePath: string,
    place: UnpackPlace,
    deleteAfter: boolean,
    targetFolder: string | null,
  ) => {
    await api.enqueueArchives([archivePath], place, deleteAfter, targetFolder);
    if (deleteAfter) {
      setBrowseTarget(null);
    }
    setView("extract");
  };

  const handleExtractStaged = (
    place: UnpackPlace,
    deleteAfter: boolean,
    targetFolder: string | null,
  ) => {
    void api.extractStaged(place, deleteAfter, targetFolder);
  };

  const activeCount = queue.jobs.filter(
    (j) =>
      j.status.kind === "queued" ||
      j.status.kind === "extracting" ||
      j.status.kind === "paused" ||
      j.status.kind === "needsPassword" ||
      j.status.kind === "needsConflict",
  ).length;
  const hasExtracting = queue.jobs.some((j) => j.status.kind === "extracting");
  const hasPaused = queue.jobs.some((j) => j.status.kind === "paused");
  const hasFinished = queue.jobs.some(
    (j) =>
      j.status.kind === "done" ||
      j.status.kind === "failed" ||
      j.status.kind === "cancelled",
  );

  const isEmpty = queue.staged.length === 0 && queue.jobs.length === 0;
  const appName = appInfo?.isDev ? strings.devAppName : strings.appName;
  const appIcon = appInfo?.isDev ? "/icon-dev.svg" : "/favicon.svg";

  return (
    <div className="relative flex h-full flex-col overflow-hidden">
      <TitleBar
        height={44}
        left={
          <div className="flex items-center gap-2 pl-3">
            <img src={appIcon} alt="" className="size-5 rounded-[4px]" draggable={false} />
            <span className="flex items-center gap-1.5 text-sm font-semibold text-fg select-none">
              {strings.appName}
              {appInfo?.isDev && <span className="fui-dev-pill">Dev</span>}
            </span>
            <nav className="ml-3 flex items-center gap-1" aria-label="Main">
              <button
                type="button"
                aria-current={view === "extract" ? "page" : undefined}
                onClick={() => setView("extract")}
                className={`relative inline-flex h-8 items-center gap-1.5 rounded-[6px] px-2.5 text-sm font-medium transition-colors cursor-pointer ${
                  view === "extract"
                    ? "text-fg"
                    : "text-fg-secondary hover:text-fg hover:bg-control"
                }`}
              >
                <Archive className="size-4" />
                <span>{strings.nav.extract}</span>
                {activeCount > 0 && (
                  <span className="ml-0.5 inline-flex min-w-[18px] items-center justify-center rounded-full bg-accent-fill px-1 text-[11px] font-medium text-on-accent tabular-nums">
                    {activeCount}
                  </span>
                )}
                {view === "extract" && (
                  <span className="absolute bottom-0 left-2 right-2 h-0.5 rounded-full bg-progress-fill" />
                )}
              </button>
              <button
                type="button"
                aria-current={view === "browse" ? "page" : undefined}
                onClick={() => setView("browse")}
                className={`relative inline-flex h-8 items-center gap-1.5 rounded-[6px] px-2.5 text-sm font-medium transition-colors cursor-pointer ${
                  view === "browse"
                    ? "text-fg"
                    : "text-fg-secondary hover:text-fg hover:bg-control"
                }`}
              >
                <FolderSearch className="size-4" />
                <span>{strings.nav.browse}</span>
                {view === "browse" && (
                  <span className="absolute bottom-0 left-2 right-2 h-0.5 rounded-full bg-progress-fill" />
                )}
              </button>
              <button
                type="button"
                aria-current={view === "settings" ? "page" : undefined}
                onClick={() => setView("settings")}
                className={`relative inline-flex h-8 items-center gap-1.5 rounded-[6px] px-2.5 text-sm font-medium transition-colors cursor-pointer ${
                  view === "settings"
                    ? "text-fg"
                    : "text-fg-secondary hover:text-fg hover:bg-control"
                }`}
              >
                <SettingsIcon className="size-4" />
                <span>{strings.nav.settings}</span>
                {view === "settings" && (
                  <span className="absolute bottom-0 left-2 right-2 h-0.5 rounded-full bg-progress-fill" />
                )}
              </button>
            </nav>
          </div>
        }
        right={
          <div className="flex items-center gap-1 pr-1">
            {updater.snapshot && (
              <TitleBarUpdateButton
                snapshot={updater.snapshot}
                onClick={() => {
                  if (updater.snapshot?.phase === "ready") {
                    void updater.apply();
                  } else if (updater.snapshot?.targetVersion) {
                    updater.openOffer();
                  } else {
                    setView("settings");
                  }
                }}
              />
            )}
            <ThemeButton
              theme={settings.appearance.theme}
              onChange={handleThemeButton}
              labels={{
                toLight: strings.titleBar.themeToLight,
                toDark: strings.titleBar.themeToDark,
                rightClickForAuto: strings.titleBar.themeAutoHint,
                followingWindows: strings.titleBar.themeFollowing,
              }}
            />
          </div>
        }
        controlLabels={{
          minimize: strings.titleBar.minimize,
          maximize: strings.titleBar.maximize,
          restore: strings.titleBar.restore,
          close: strings.titleBar.close,
        }}
      />

      <main
        className={
          view === "browse"
            ? "flex flex-1 min-h-0 flex-col overflow-hidden"
            : "flex-1 overflow-y-auto px-5 pt-4 pb-5"
        }
      >
        <div
          className={
            view === "browse" ? "flex h-full min-h-0 flex-1 flex-col overflow-hidden" : "hidden"
          }
        >
          <ArchiveBrowser
            onTestArchives={testArchives}
            target={browseTarget}
            defaultPlace={settings.defaultPlace}
            defaultDelete={settings.defaultDelete}
            onBrowseArchive={(path, pw, save) => api.browseArchive(path, pw, save)}
            onOpenEntry={(archivePath, entryIndex, pw, save) =>
              api.openArchiveEntry(archivePath, entryIndex, pw, save)
            }
            onExtractSelected={handleExtractSelected}
            onExtractAll={handleExtractAllFromBrowser}
            onPickArchive={() => api.pickSingleArchive()}
            onPickFolder={(defaultPath) => api.pickFolder(defaultPath)}
            onChooseAnother={(path) => openInBrowser(path)}
            onErrorToast={(msg) => toast.show({ tone: "error", title: msg })}
            onListPlaces={() => api.listBrowsePlaces()}
            onListDirectory={(path) => api.listBrowseDirectory(path)}
            onExtractFolderArchives={(paths, place, deleteAfter) => {
              void api.enqueueArchives(paths, place, deleteAfter, null);
              setView("extract");
            }}
            onRevealInExplorer={(path) => api.revealInExplorer(path)}
          />
        </div>

        {view === "browse" ? null : (
          <div className="mx-auto max-w-3xl flex flex-col gap-4">
            {view === "settings" && appInfo ? (
              <SettingsView
                backdropChoice={backdropChoice}
                onBackdropChange={saveBackdrop}
                appInfo={appInfo}
                settings={settings}
                contextMenuStatus={contextMenuStatus}
                fileAssociationsStatus={fileAssociationsStatus}
                passwordsBase={passwordsBase}
                passwordsPath={passwordsPath}
                onSaveSettings={handleSaveSettings}
                onSavePasswords={handleSavePasswords}
                onRefreshFileAssociations={refreshFileAssociations}
                onReapplyFileAssociations={() => {
                  void api
                    .reapplyFileAssociations()
                    .catch(() => {
                      toast.show({
                        tone: "error",
                        title: strings.settings.fileAssociationsErrorToast,
                      });
                    })
                    .then(refreshFileAssociations);
                }}
                onOpenDefaultApps={() => {
                  void api.openDefaultAppsSettings().catch(() => {
                    toast.show({
                      tone: "error",
                      title: strings.settings.openDefaultAppsErrorToast,
                    });
                  });
                }}
                onOpenDataFolder={() => void api.openDataFolder()}
                onOpenPasswordsFolder={() => void api.openPasswordsFolder()}
                onOpenWhatsNew={openWhatsNew}
                hasUnseen={hasUnseenUpdates}
                onMoveData={handleMoveData}
                dataMoveError={dataMoveError}
                updater={
                  updater.snapshot
                    ? {
                        snapshot: updater.snapshot,
                        idleActivityDetail: "active extractions",
                        onCheckNow: () => void updater.checkNow(),
                        onViewUpdate: () => updater.openOffer(),
                        onDownloadAndInstall: () => void updater.download(),
                        onCancelDownload: () => void updater.cancel(),
                        onRestartToUpdate: () => void updater.apply(),
                        onRetry: () => {
                          if (updater.snapshot?.targetVersion) {
                            void updater.download();
                          } else {
                            void updater.checkNow();
                          }
                        },
                        onOpenReleasePage: () => {
                          void openUrl("https://github.com/Fuzen777/Hodoku/releases");
                        },
                        onSwitchToPortable: () => updater.switchToPortable(),
                        onRepairInstallation: () => updater.repairInstallation(),
                        onChangeMode: (mode) => void updater.setMode(mode),
                      }
                    : undefined
                }
              />
            ) : isEmpty ? (
              <div className="flex flex-col items-center justify-center rounded-[12px] border border-dashed border-line bg-surface px-6 py-16 text-center mt-6">
                <Archive className="size-10 text-fg-muted mb-3" />
                <h1 className="text-[20px] font-semibold text-fg">{strings.empty.title}</h1>
                <p className="mt-1.5 max-w-sm text-sm text-fg-secondary">{strings.empty.body}</p>
                <Button
                  variant="primary"
                  size="md"
                  className="mt-5"
                  onClick={() => void handleAddArchives()}
                >
                  <FolderPlus className="size-4" />
                  {strings.empty.chooseFiles}
                </Button>
              </div>
            ) : (
              <>
                {queue.staged.length > 0 && (
                  <StagedPanel
                    onTestArchives={testArchives}
                    key={`${settings.defaultPlace}-${settings.defaultDelete}`}
                    staged={queue.staged}
                    defaultPlace={settings.defaultPlace}
                    defaultDelete={settings.defaultDelete}
                    onPickFolder={() => api.pickFolder()}
                    onBrowseArchive={openInBrowser}
                    onRemoveStaged={(path) => void api.removeStaged(path)}
                    onClearStaged={() => void api.clearStaged()}
                    onExtract={handleExtractStaged}
                  />
                )}

                {queue.upfrontPrompt && (
                  <UpfrontPasswordCard
                    prompt={queue.upfrontPrompt}
                    onSubmit={(pw, save) => api.submitBatchPassword(pw, save)}
                    onSkip={() => void api.skipBatchPasswords()}
                  />
                )}

                {queue.jobs.length > 0 && (
                  <QueueSection
                    jobs={queue.jobs}
                    hasExtracting={hasExtracting}
                    hasPaused={hasPaused}
                    hasFinished={hasFinished}
                    onAddArchives={() => void handleAddArchives()}
                    onPauseAll={() => void api.pauseAll()}
                    onResumeAll={() => void api.resumeAll()}
                    onClearFinished={() => void api.clearFinished()}
                    onPause={(id) => void api.pauseJob(id)}
                    onResume={(id) => void api.resumeJob(id)}
                    onCancel={(id) => void api.cancelJob(id)}
                    onRetry={(id) => void api.retryJob(id)}
                    onRemove={(id) => void api.removeJob(id)}
                    onOpenFolder={(path) => void api.openPath(path)}
                    onSubmitPassword={(id, pw, save) => void api.submitPassword(id, pw, save)}
                    onResolveConflict={(
                      id: number,
                      action: ConflictAction | null,
                      applyToAll: boolean,
                    ) => void api.resolveConflict(id, action, applyToAll)}
                  />
                )}
              </>
            )}
          </div>
        )}
      </main>

      {dragging && (
        <div className="fui-floating pointer-events-none fixed inset-x-0 bottom-0 top-[44px] z-40 flex items-center justify-center bg-scrim p-6">
          <div className="flex flex-col items-center gap-2 rounded-[16px] border-2 border-dashed border-accent bg-surface px-10 py-8 text-center shadow-xl">
            <Upload className="size-8 text-accent" />
            <p className="text-base font-semibold text-fg">{strings.drop.overlayTitle}</p>
            <p className="text-xs text-fg-secondary">{strings.drop.overlayBody}</p>
          </div>
        </div>
      )}

      {whatsNewModalMode !== null && (
        <WhatsNewModal
          open
          mode={whatsNewModalMode}
          appName={appName}
          appIcon={<img src={appIcon} alt="" className="size-10 rounded-[8px]" />}
          repoUrl="https://github.com/Fuzen777/Hodoku"
          currentVersion={appInfo?.version ?? "0.0.0"}
          previousVersion={whatsNewModalMode === "post-update" ? postUpdatePreviousVersion : null}
          releases={whatsNewModalMode === "post-update" ? postUpdateReleases : allReleases}
          onOpenExternal={(url) => void openUrl(url)}
          onOpenHistory={
            whatsNewModalMode === "post-update"
              ? () => {
                  markChangelogSeen();
                  setWhatsNewModalMode("history");
                }
              : undefined
          }
          onClose={() => {
            markChangelogSeen();
            setWhatsNewModalMode(null);
          }}
        />
      )}

      {updater.offerState && (
        <WhatsNewModal
          open={updater.offerOpen}
          mode="offer"
          appName={appName}
          appIcon={<img src={appIcon} alt="" className="size-10 rounded-[8px]" />}
          repoUrl="https://github.com/Fuzen777/Hodoku"
          currentVersion={appInfo?.version ?? "0.0.0"}
          releases={updater.offerReleases}
          offer={updater.offerState}
          onInstallUpdate={() => {
            if (updater.offerState?.phase === "ready") {
              void updater.apply();
            } else {
              void updater.download();
            }
          }}
          onCancelDownload={() => void updater.cancel()}
          onRetryUpdate={() => void updater.download()}
          onOpenExternal={(url) => void openUrl(url)}
          onClose={updater.closeOffer}
        />
      )}
    </div>
  );
}

export function App() {
  return (
    <ContextMenuProvider suppressNativeMenu allowEditableNativeMenu>
      <ToastProvider bottomOffset={16}>
        <HodokuApp />
      </ToastProvider>
    </ContextMenuProvider>
  );
}
export default App;
