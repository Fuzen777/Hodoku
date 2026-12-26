import { ExternalLink, FolderOpen } from "lucide-react";
import {
  DataLocationRow,
  WhatsNewAboutCard,
  type AboutUpdaterProps,
} from "@fuzen/ui/react";
import { strings } from "../strings";
import type {
  AppInfo,
  AttentionMode,
  ContextMenuStatus,
  FileAssociationsStatus,
  OpenAction,
  Settings,
  Theme,
  UnpackPlace,
  WindowBackdrop,
} from "../types";
import { Button } from "./Button";
import { NumberStepper } from "./NumberStepper";
import { PasswordPills } from "./PasswordPills";
import { SegmentedControl } from "./SegmentedControl";

export interface SettingsViewProps {
  appInfo: AppInfo;
  settings: Settings;
  contextMenuStatus: ContextMenuStatus;
  fileAssociationsStatus: FileAssociationsStatus;
  passwordsBase: string[];
  passwordsPath: string;
  onSaveSettings: (next: Settings) => Promise<void>;
  onSavePasswords: (next: string[]) => Promise<boolean>;
  onOpenDefaultApps: () => void;
  onOpenDataFolder: () => void;
  onOpenPasswordsFolder: () => void;
  onOpenWhatsNew: () => void;
  onMoveData?: (toLocal: boolean) => void | Promise<void>;
  dataMoveError?: string | null;
  updater?: AboutUpdaterProps;
}

const PLACE_OPTIONS = [
  { value: "smart" as const, label: strings.staged.placeSmart },
  { value: "archiveFolder" as const, label: strings.staged.placeFolder },
  { value: "inPlace" as const, label: strings.staged.placeHere },
];

const DRIVE_CONCURRENCY_OPTIONS = [
  { value: "0", label: strings.settings.driveConcurrencyAuto },
  { value: "1", label: "1" },
  { value: "2", label: "2" },
  { value: "3", label: "3" },
  { value: "4", label: "4" },
];

const THEME_OPTIONS = [
  { value: "auto" as const, label: strings.settings.themeAuto },
  { value: "light" as const, label: strings.settings.themeLight },
  { value: "dark" as const, label: strings.settings.themeDark },
];

const OPEN_ACTION_OPTIONS = [
  { value: "browse" as const, label: strings.settings.openActionBrowse },
  { value: "stage" as const, label: strings.settings.openActionStage },
  { value: "extract" as const, label: strings.settings.openActionExtract },
];

function openActionHint(action: OpenAction): string {
  switch (action) {
    case "browse":
      return strings.settings.openActionHintBrowse;
    case "stage":
      return strings.settings.openActionHintStage;
    case "extract":
      return strings.settings.openActionHintExtract;
  }
}

const ATTENTION_OPTIONS = [
  { value: "notifyOnly" as const, label: strings.settings.attentionNotifyOnly },
  { value: "showAndFlash" as const, label: strings.settings.attentionShowAndFlash },
  { value: "bringToFront" as const, label: strings.settings.attentionBringToFront },
];

function attentionHint(mode: AttentionMode): string {
  switch (mode) {
    case "notifyOnly":
      return strings.settings.attentionHintNotifyOnly;
    case "showAndFlash":
      return strings.settings.attentionHintShowAndFlash;
    case "bringToFront":
      return strings.settings.attentionHintBringToFront;
  }
}

export function SettingsView({
  appInfo,
  settings,
  contextMenuStatus,
  fileAssociationsStatus,
  passwordsBase,
  passwordsPath,
  onSaveSettings,
  onSavePasswords,
  onOpenDefaultApps,
  onOpenDataFolder,
  onOpenPasswordsFolder,
  onOpenWhatsNew,
  onMoveData,
  dataMoveError,
  updater,
}: SettingsViewProps) {
  const update = (patch: Partial<Settings>) => {
    void onSaveSettings({ ...settings, ...patch });
  };

  const backdropOptions = [
    { value: "solid" as const, label: strings.settings.backdropSolid },
    {
      value: "mica" as const,
      label: strings.settings.backdropMica,
      disabled: !appInfo.backdropSupport.mica,
      tooltip: appInfo.backdropSupport.mica ? undefined : strings.settings.backdropUnavailable,
    },
    {
      value: "micaAlt" as const,
      label: strings.settings.backdropMicaAlt,
      disabled: !appInfo.backdropSupport.micaAlt,
      tooltip: appInfo.backdropSupport.micaAlt ? undefined : strings.settings.backdropUnavailable,
    },
    {
      value: "acrylic" as const,
      label: strings.settings.backdropAcrylic,
      disabled: !appInfo.backdropSupport.acrylic,
      tooltip: appInfo.backdropSupport.acrylic ? undefined : strings.settings.backdropUnavailable,
    },
  ];

  return (
    <div className="flex flex-col gap-5 pb-6">
      <h1 className="text-[20px] font-semibold text-fg">{strings.settings.title}</h1>

      <section className="rounded-[12px] border border-line bg-surface p-4 flex flex-col gap-4">
        <h2 className="text-sm font-semibold text-fg">{strings.settings.defaultsSection}</h2>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="text-sm text-fg">{strings.settings.defaultPlace}</span>
          <SegmentedControl<UnpackPlace>
            ariaLabel={strings.settings.defaultPlace}
            options={PLACE_OPTIONS}
            value={settings.defaultPlace}
            onChange={(defaultPlace) => update({ defaultPlace })}
          />
        </div>

        <label className="flex items-start justify-between gap-4 cursor-pointer select-none">
          <span className="flex flex-col">
            <span className="text-sm text-fg">{strings.settings.defaultDelete}</span>
            <span className="text-xs text-fg-muted">{strings.settings.defaultDeleteHint}</span>
          </span>
          <input
            type="checkbox"
            checked={settings.defaultDelete}
            onChange={(event) => update({ defaultDelete: event.target.checked })}
            className="mt-1 size-4 accent-[var(--color-accent-fill)] cursor-pointer"
          />
        </label>

        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex flex-col max-w-md">
            <label htmlFor="show-window-after" className="text-sm text-fg">
              {strings.settings.showWindowAfter}
            </label>
            <span className="text-xs text-fg-muted">{strings.settings.showWindowAfterHint}</span>
          </div>
          <NumberStepper
            id="show-window-after"
            value={settings.showWindowAfterSecs}
            min={0}
            max={30}
            step={0.5}
            unit={strings.settings.secondsUnit}
            onChange={(showWindowAfterSecs) => update({ showWindowAfterSecs })}
          />
        </div>

        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex flex-col max-w-md">
            <label htmlFor="password-prompt-timeout" className="text-sm text-fg">
              {strings.settings.passwordPromptTimeout}
            </label>
            <span className="text-xs text-fg-muted">
              {strings.settings.passwordPromptTimeoutHint}
            </span>
          </div>
          <NumberStepper
            id="password-prompt-timeout"
            value={settings.passwordPromptTimeoutSecs}
            min={0}
            max={300}
            step={5}
            unit={strings.settings.secondsUnit}
            onChange={(passwordPromptTimeoutSecs) => update({ passwordPromptTimeoutSecs })}
          />
        </div>

        <div className="flex flex-wrap items-start justify-between gap-4">
          <div className="flex flex-col max-w-md">
            <span className="text-sm text-fg">{strings.settings.driveConcurrency}</span>
            <span className="text-xs text-fg-muted">
              {strings.settings.driveConcurrencyHint}
            </span>
          </div>
          <SegmentedControl<string>
            ariaLabel={strings.settings.driveConcurrency}
            options={DRIVE_CONCURRENCY_OPTIONS}
            value={String(settings.driveConcurrency)}
            onChange={(driveConcurrency) => update({ driveConcurrency: Number(driveConcurrency) })}
          />
        </div>
      </section>

      <section className="rounded-[12px] border border-line bg-surface p-4 flex flex-col gap-3">
        <h2 className="text-sm font-semibold text-fg">{strings.settings.contextMenuSection}</h2>

        <label className="flex items-start justify-between gap-4 cursor-pointer select-none">
          <span className="flex flex-col">
            <span className="text-sm text-fg">{strings.settings.contextMenuEnabled}</span>
            <span className="text-xs text-fg-muted">
              {appInfo.portable
                ? strings.settings.contextMenuEnabledHintPortable
                : strings.settings.contextMenuEnabledHintInstalled}
            </span>
          </span>
          <input
            type="checkbox"
            checked={settings.contextMenu.enabled ?? !appInfo.portable}
            onChange={(event) =>
              update({
                contextMenu: {
                  ...settings.contextMenu,
                  enabled: event.target.checked,
                },
              })
            }
            className="mt-1 size-4 accent-[var(--color-accent-fill)] cursor-pointer"
          />
        </label>

        {contextMenuStatus.registered &&
          !contextMenuStatus.ownedByThisCopy &&
          contextMenuStatus.holderPath && (
            <p className="rounded-[8px] border border-line bg-control px-3 py-2 text-xs text-warning font-mono break-all">
              {strings.settings.contextMenuOwnedElsewhere(contextMenuStatus.holderPath)}
            </p>
          )}
      </section>

      <section className="rounded-[12px] border border-line bg-surface p-4 flex flex-col gap-4">
        <h2 className="text-sm font-semibold text-fg">
          {strings.settings.fileAssociationsSection}
        </h2>

        <div className="flex flex-col gap-2">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span className="text-sm text-fg">{strings.settings.openActionLabel}</span>
            <SegmentedControl<OpenAction>
              ariaLabel={strings.settings.openActionLabel}
              options={OPEN_ACTION_OPTIONS}
              value={settings.openAction}
              onChange={(openAction) => update({ openAction })}
            />
          </div>
          <span className="text-xs text-fg-muted">
            {openActionHint(settings.openAction)}
          </span>
        </div>

        <label className="flex items-start justify-between gap-4 cursor-pointer select-none">
          <span className="flex flex-col">
            <span className="text-sm text-fg">{strings.settings.fileAssociationsEnabled}</span>
            <span className="text-xs text-fg-muted">
              {appInfo.portable
                ? strings.settings.fileAssociationsEnabledHintPortable
                : strings.settings.fileAssociationsEnabledHintInstalled}
            </span>
          </span>
          <input
            type="checkbox"
            checked={settings.fileAssociations.enabled ?? !appInfo.portable}
            onChange={(event) =>
              update({
                fileAssociations: {
                  ...settings.fileAssociations,
                  enabled: event.target.checked,
                },
              })
            }
            className="mt-1 size-4 accent-[var(--color-accent-fill)] cursor-pointer"
          />
        </label>

        {fileAssociationsStatus.registered &&
          !fileAssociationsStatus.ownedByThisCopy &&
          fileAssociationsStatus.holderPath && (
            <p className="rounded-[8px] border border-line bg-control px-3 py-2 text-xs text-warning font-mono break-all">
              {strings.settings.fileAssociationsOwnedElsewhere(fileAssociationsStatus.holderPath)}
            </p>
          )}

        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="text-xs text-fg-muted">{strings.settings.openDefaultAppsHint}</span>
          <span
            className="inline-flex"
            data-tooltip={
              !fileAssociationsStatus.registered
                ? strings.settings.openDefaultAppsDisabledHint
                : undefined
            }
          >
            <Button
              variant="secondary"
              size="sm"
              disabled={!fileAssociationsStatus.registered}
              onClick={onOpenDefaultApps}
            >
              <ExternalLink className="size-3.5" />
              {strings.settings.openDefaultApps}
            </Button>
          </span>
        </div>
      </section>

      <section className="rounded-[12px] border border-line bg-surface p-4 flex flex-col gap-3">
        <div className="flex items-start justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-fg">{strings.settings.passwordsSection}</h2>
            <p className="text-xs text-fg-muted">{strings.settings.passwordsHint}</p>
          </div>
          <Button variant="secondary" size="sm" onClick={onOpenPasswordsFolder}>
            <FolderOpen className="size-3.5" />
            {strings.settings.openPasswordsFolder}
          </Button>
        </div>

        <PasswordPills passwords={passwordsBase} onChange={onSavePasswords} />

        <span className="truncate text-[11px] font-mono text-fg-muted" data-tooltip={passwordsPath}>
          {passwordsPath}
        </span>
      </section>

      <section className="rounded-[12px] border border-line bg-surface p-4 flex flex-col gap-4">
        <h2 className="text-sm font-semibold text-fg">{strings.settings.notificationsSection}</h2>

        <div className="flex flex-col gap-2">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <span className="text-sm text-fg">{strings.settings.attentionModeLabel}</span>
            <SegmentedControl<AttentionMode>
              ariaLabel={strings.settings.attentionModeLabel}
              options={ATTENTION_OPTIONS}
              value={settings.notifications.attentionMode}
              onChange={(attentionMode) =>
                update({
                  notifications: {
                    ...settings.notifications,
                    attentionMode,
                  },
                })
              }
            />
          </div>
          <span className="text-xs text-fg-muted">
            {attentionHint(settings.notifications.attentionMode)}
          </span>
        </div>

        <label className="flex items-start justify-between gap-4 cursor-pointer select-none">
          <span className="flex flex-col">
            <span className="text-sm text-fg">{strings.settings.errorNotificationsLabel}</span>
            <span className="text-xs text-fg-muted">
              {strings.settings.errorNotificationsHint}
            </span>
          </span>
          <input
            type="checkbox"
            checked={settings.notifications.errorNotifications}
            onChange={(event) =>
              update({
                notifications: {
                  ...settings.notifications,
                  errorNotifications: event.target.checked,
                },
              })
            }
            className="mt-1 size-4 accent-[var(--color-accent-fill)] cursor-pointer"
          />
        </label>
      </section>

      <section className="rounded-[12px] border border-line bg-surface p-4 flex flex-col gap-4">
        <h2 className="text-sm font-semibold text-fg">{strings.settings.appearanceSection}</h2>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="text-sm text-fg">{strings.settings.themeLabel}</span>
          <SegmentedControl<Theme>
            ariaLabel={strings.settings.themeLabel}
            options={THEME_OPTIONS}
            value={settings.appearance.theme}
            onChange={(theme) => update({ appearance: { ...settings.appearance, theme } })}
          />
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <span className="text-sm text-fg">{strings.settings.backdropLabel}</span>
          <SegmentedControl<WindowBackdrop>
            ariaLabel={strings.settings.backdropLabel}
            options={backdropOptions}
            value={settings.appearance.backdrop}
            onChange={(backdrop) => update({ appearance: { ...settings.appearance, backdrop } })}
          />
        </div>
      </section>

      <section className="rounded-[12px] border border-line bg-surface p-4 flex flex-col gap-3">
        <h2 className="text-sm font-semibold text-fg">{strings.settings.aboutSection}</h2>

        <WhatsNewAboutCard
          appName={strings.appName}
          version={appInfo.version}
          autoOpen={settings.whatsNew.autoOpen}
          hasUnseen={false}
          onOpenWhatsNew={onOpenWhatsNew}
          onToggleAutoOpen={(autoOpen) => update({ whatsNew: { autoOpen } })}
          updater={updater}
        />

        {onMoveData && (
          <DataLocationRow
            state={{
              dataLocation: appInfo.dataLocation,
              canUseLocalData: appInfo.canUseLocalData,
              dataFolder: appInfo.dataFolder,
              otherDataFolder: appInfo.otherDataFolder,
            }}
            error={dataMoveError}
            onOpenFolder={onOpenDataFolder}
            onMoveData={onMoveData}
          />
        )}
      </section>
    </div>
  );
}
