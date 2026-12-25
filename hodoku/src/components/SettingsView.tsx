import { useState } from "react";
import { FolderOpen } from "lucide-react";
import { WhatsNewAboutRow } from "@fuzen/ui/react";
import { strings } from "../strings";
import type {
  AppInfo,
  ContextMenuStatus,
  Settings,
  Theme,
  UnpackPlace,
  WindowBackdrop,
} from "../types";
import { Button } from "./Button";
import { NumberStepper } from "./NumberStepper";
import { SegmentedControl } from "./SegmentedControl";

export interface SettingsViewProps {
  appInfo: AppInfo;
  settings: Settings;
  contextMenuStatus: ContextMenuStatus;
  passwordsBase: string[];
  passwordsPath: string;
  onSaveSettings: (next: Settings) => Promise<void>;
  onSavePasswords: (base: string[], text: string) => Promise<void>;
  onOpenDataFolder: () => void;
  onOpenPasswordsFolder: () => void;
  onOpenWhatsNew: () => void;
}

const PLACE_OPTIONS = [
  { value: "smart" as const, label: strings.staged.placeSmart },
  { value: "archiveFolder" as const, label: strings.staged.placeFolder },
  { value: "inPlace" as const, label: strings.staged.placeHere },
];

const THEME_OPTIONS = [
  { value: "auto" as const, label: strings.settings.themeAuto },
  { value: "light" as const, label: strings.settings.themeLight },
  { value: "dark" as const, label: strings.settings.themeDark },
];

export function SettingsView({
  appInfo,
  settings,
  contextMenuStatus,
  passwordsBase,
  passwordsPath,
  onSaveSettings,
  onSavePasswords,
  onOpenDataFolder,
  onOpenPasswordsFolder,
  onOpenWhatsNew,
}: SettingsViewProps) {
  const initialBoxText = passwordsBase.join("\n");
  const [boxText, setBoxText] = useState(initialBoxText);
  const [savingPasswords, setSavingPasswords] = useState(false);
  const isDirty = boxText !== initialBoxText;

  const update = (patch: Partial<Settings>) => {
    void onSaveSettings({ ...settings, ...patch });
  };

  const backdropOptions = [
    { value: "off" as const, label: strings.settings.backdropOff },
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
    {
      value: "acrylicAlt" as const,
      label: strings.settings.backdropAcrylicAlt,
      disabled: !appInfo.backdropSupport.acrylic,
      tooltip: appInfo.backdropSupport.acrylic ? undefined : strings.settings.backdropUnavailable,
    },
  ];

  const handleSavePasswords = async () => {
    setSavingPasswords(true);
    try {
      await onSavePasswords(passwordsBase, boxText);
    } finally {
      setSavingPasswords(false);
    }
  };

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

        <textarea
          value={boxText}
          onChange={(event) => setBoxText(event.target.value)}
          placeholder={strings.settings.passwordsPlaceholder}
          rows={5}
          spellCheck={false}
          className="w-full rounded-[8px] border border-line bg-control p-2.5 font-mono text-xs text-fg outline-none focus:border-progress-fill resize-y"
        />

        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="truncate text-[11px] font-mono text-fg-muted" data-tooltip={passwordsPath}>
            {passwordsPath}
          </span>
          <div className="flex items-center gap-2">
            {isDirty && (
              <span className="text-xs font-medium text-warning">
                {strings.settings.unsavedChanges}
              </span>
            )}
            <Button
              variant="ghost"
              size="sm"
              disabled={!isDirty || savingPasswords}
              onClick={() => setBoxText(initialBoxText)}
            >
              {strings.settings.discard}
            </Button>
            <Button
              variant="primary"
              size="sm"
              loading={savingPasswords}
              disabled={!isDirty}
              onClick={() => void handleSavePasswords()}
            >
              {strings.settings.save}
            </Button>
          </div>
        </div>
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

        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex items-center gap-2 text-sm text-fg tabular-nums">
            <span className="text-fg-secondary">{strings.settings.versionLabel}</span>
            <span className="font-medium">v{appInfo.version}</span>
            {appInfo.portable && (
              <span className="rounded-[4px] bg-control border border-line px-1.5 py-0.5 text-[11px] font-medium text-fg-secondary">
                {strings.settings.portableBadge}
              </span>
            )}
          </div>
          <Button variant="secondary" size="sm" onClick={onOpenDataFolder}>
            <FolderOpen className="size-3.5" />
            {strings.settings.openDataFolder}
          </Button>
        </div>

        <WhatsNewAboutRow
          appName={strings.appName}
          version={appInfo.version}
          autoOpen={settings.whatsNew.autoOpen}
          hasUnseen={false}
          onOpenWhatsNew={onOpenWhatsNew}
          onToggleAutoOpen={(autoOpen) => update({ whatsNew: { autoOpen } })}
        />
      </section>
    </div>
  );
}
