import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { JobRow } from "./components/JobRow";
import { QueueSection } from "./components/QueueSection";
import { SettingsView } from "./components/SettingsView";
import { StagedPanel } from "./components/StagedPanel";
import { loadBackdropChoices } from "./theme";
import type { JobSnapshot } from "./types";

function baseJob(overrides: Partial<JobSnapshot> = {}): JobSnapshot {
  return {
    id: 1,
    name: "Album.zip",
    archivePath: "D:\\Archives\\Album.zip",
    partsCount: 1,
    format: "ZIP",
    drive: "D:",
    place: "smart",
    deleteAfter: false,
    targetFolder: null,
    status: { kind: "extracting" },
    progress: { bytesDone: 500, bytesTotal: 1000, filesDone: 1, filesTotal: 2 },
    bytesPerSec: 1024,
    etaSeconds: 1,
    createdMs: 0,
    ...overrides,
  };
}

describe("StagedPanel", () => {
  it("submits selected place and delete toggle", () => {
    const onExtract = vi.fn();
    render(
      <StagedPanel
        staged={[
          {
            archivePath: "D:\\Album.zip",
            name: "Album.zip",
            format: "ZIP",
            partsCount: 1,
            sizeBytes: 2048,
            folder: "D:\\",
          },
        ]}
        defaultPlace="smart"
        defaultDelete={false}
        onPickFolder={async () => null}
        onRemoveStaged={vi.fn()}
        onClearStaged={vi.fn()}
        onExtract={onExtract}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "Folder" }));
    fireEvent.click(screen.getByRole("checkbox", { name: /Delete Archive After Extracting/i }));
    fireEvent.click(screen.getByRole("button", { name: "Extract & Delete" }));

    expect(onExtract).toHaveBeenCalledWith("archiveFolder", true, null);
  });
});

describe("JobRow prompts", () => {
  it("defaults Save for Future checked and submits entered password", () => {
    const onSubmitPassword = vi.fn();
    render(
      <JobRow
        job={baseJob({ status: { kind: "needsPassword", wrongAttempts: 0 } })}
        onPause={vi.fn()}
        onResume={vi.fn()}
        onCancel={vi.fn()}
        onRetry={vi.fn()}
        onRemove={vi.fn()}
        onOpenFolder={vi.fn()}
        onSubmitPassword={onSubmitPassword}
        onResolveConflict={vi.fn()}
      />,
    );

    const saveBox = screen.getByRole("checkbox", { name: /Save for Future/i });
    expect(saveBox).toBeChecked();

    fireEvent.change(screen.getByPlaceholderText("Enter Password"), {
      target: { value: "hunter2" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Unlock" }));
    expect(onSubmitPassword).toHaveBeenCalledWith(1, "hunter2", true);
  });

  it("resolves conflicts with Apply to All flag", () => {
    const onResolveConflict = vi.fn();
    render(
      <JobRow
        job={baseJob({
          status: {
            kind: "needsConflict",
            conflict: {
              existingPath: "D:\\Archives\\Album",
              name: "Album",
              incomingIsDir: true,
              existingIsDir: true,
            },
          },
        })}
        onPause={vi.fn()}
        onResume={vi.fn()}
        onCancel={vi.fn()}
        onRetry={vi.fn()}
        onRemove={vi.fn()}
        onOpenFolder={vi.fn()}
        onSubmitPassword={vi.fn()}
        onResolveConflict={onResolveConflict}
      />,
    );

    expect(screen.queryByRole("button", { name: "Skip" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("checkbox", { name: /Apply to All/i }));
    fireEvent.click(screen.getByRole("button", { name: "Merge" }));
    expect(onResolveConflict).toHaveBeenCalledWith(1, "merge", true);
    fireEvent.click(screen.getByRole("button", { name: "Keep Both" }));
    expect(onResolveConflict).toHaveBeenCalledWith(1, "keepBoth", true);
  });
});

describe("Backdrop options", () => {
  it("adopts the old effect once and respects independent theme preferences", () => {
    const adopted = loadBackdropChoices("mica", null);
    expect(adopted.dark).toEqual({ backdrop: "mica", strength: 80 });
    expect(adopted.light).toEqual(adopted.dark);
    const saved = { ...adopted, light: { backdrop: "acrylic", strength: 45 } };
    expect(loadBackdropChoices("solid", JSON.stringify(saved))).toEqual(saved);
  });

  it("offers shared effects and the strength slider", () => {
    const onSaveSettings = vi.fn(async () => {});
    const onOpenDefaultApps = vi.fn();
    render(
      <SettingsView
        backdropChoice={{ backdrop: "mica", strength: 80 }}
        onBackdropChange={vi.fn()}
        appInfo={{
          version: "0.1.24",
          isDev: false,
          portable: false,
          installStatus: "installed",
          dataLocation: "appdata",
          dataFolder: "C:\\Data",
          otherDataFolder: "D:\\Apps\\Hodoku\\data",
          canUseLocalData: true,
          passwordsFile: "C:\\Data\\archive-passwords.txt",
          backdropSupport: { mica: true, micaAlt: true, acrylic: true },
        }}
        settings={{
          defaultPlace: "smart",
          defaultDelete: false,
          openAction: "browse",
          showWindowAfterSecs: 3,
          passwordPromptTimeoutSecs: 15,
          driveConcurrency: 0,
          contextMenu: { enabled: null, useSubmenu: true, entries: [] },
          fileAssociations: { enabled: null },
          notifications: { attentionMode: "bringToFront", errorNotifications: true },
          appearance: { theme: "light", backdrop: "solid" },
          whatsNew: { autoOpen: true },
          updateMode: "notify",
          lastRunVersion: null,
        }}
        contextMenuStatus={{ registered: false, ownedByThisCopy: false, holderPath: null }}
        fileAssociationsStatus={{
          registered: false,
          ownedByThisCopy: false,
          defaultAppsUri: "ms-settings:defaultapps",
          effectiveIds: [],
          entries: [
            {
              id: ".zip",
              kind: "fileExtension",
              target: ".zip",
              label: ".zip",
              group: "common",
              ownerKind: "other",
              ownerLabel: "Bandizip",
              canDirectClaim: false,
            },
            {
              id: ".7z",
              kind: "fileExtension",
              target: ".7z",
              label: ".7z",
              group: "common",
              ownerKind: "unclaimed",
              canDirectClaim: true,
            },
          ],
        }}
        passwordsBase={[]}
        passwordsPath="C:\\Data\\archive-passwords.txt"
        onSaveSettings={onSaveSettings}
        onSavePasswords={async () => true}
        onRefreshFileAssociations={vi.fn()}
        onReapplyFileAssociations={vi.fn()}
        onOpenDefaultApps={onOpenDefaultApps}
        onOpenDataFolder={vi.fn()}
        onOpenPasswordsFolder={vi.fn()}
        onOpenWhatsNew={vi.fn()}
      />,
    );

    expect(screen.getByRole("slider", { name: "Transparency Strength" })).toHaveValue("80");
    expect(screen.getByRole("radio", { name: "Mica" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Mica Alt" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Acrylic" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Off" })).toBeInTheDocument();
    expect(screen.queryByRole("radio", { name: "Acrylic Alt" })).not.toBeInTheDocument();

    expect(screen.getByRole("button", { name: "Notify Only" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Show & Flash" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Bring to Front" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Show & Flash" }));
    expect(onSaveSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        notifications: { attentionMode: "showAndFlash", errorNotifications: true },
      }),
    );
    fireEvent.click(screen.getByRole("checkbox", { name: /Error Notifications/i }));
    expect(onSaveSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        notifications: { attentionMode: "bringToFront", errorNotifications: false },
      }),
    );

    expect(screen.getByRole("button", { name: "1" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "2" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "3" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "4" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "2" }));
    expect(onSaveSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        driveConcurrency: 2,
      }),
    );

    expect(screen.getByRole("button", { name: "Open in Browse" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stage in Extract" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Extract Immediately" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Extract Immediately" }));
    expect(onSaveSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        openAction: "extract",
      }),
    );

    fireEvent.click(screen.getByRole("button", { name: "Common" }));
    expect(onSaveSettings).toHaveBeenCalledWith(
      expect.objectContaining({
        fileAssociations: { enabled: true, extensions: [".7z", ".zip"] },
      }),
    );

    expect(screen.getByRole("button", { name: "Open Windows Default Apps" })).toBeDisabled();
  });

  it("enables Open Windows Default Apps when registered and warns when owned elsewhere", () => {
    const onOpenDefaultApps = vi.fn();
    const onReapplyFileAssociations = vi.fn();
    render(
      <SettingsView
        backdropChoice={{ backdrop: "mica", strength: 80 }}
        onBackdropChange={vi.fn()}
        appInfo={{
          version: "0.1.24",
          isDev: false,
          portable: true,
          installStatus: "portable",
          dataLocation: "local",
          dataFolder: "D:\\Portable\\data",
          otherDataFolder: "C:\\Data",
          canUseLocalData: true,
          passwordsFile: "C:\\Data\\archive-passwords.txt",
          backdropSupport: { mica: true, micaAlt: true, acrylic: true },
        }}
        settings={{
          defaultPlace: "smart",
          defaultDelete: false,
          openAction: "browse",
          showWindowAfterSecs: 3,
          passwordPromptTimeoutSecs: 15,
          driveConcurrency: 0,
          contextMenu: { enabled: null, useSubmenu: true, entries: [] },
          fileAssociations: { enabled: true, extensions: [".zip"] },
          notifications: { attentionMode: "bringToFront", errorNotifications: true },
          appearance: { theme: "light", backdrop: "solid" },
          whatsNew: { autoOpen: true },
          updateMode: "notify",
          lastRunVersion: null,
        }}
        contextMenuStatus={{ registered: false, ownedByThisCopy: false, holderPath: null }}
        fileAssociationsStatus={{
          registered: true,
          ownedByThisCopy: false,
          holderPath: "C:\\Installed\\Hodoku.exe",
          defaultAppsUri: "ms-settings:defaultapps?registeredAppUser=Hodoku",
          effectiveIds: [".zip"],
          entries: [
            {
              id: ".zip",
              kind: "fileExtension",
              target: ".zip",
              label: ".zip",
              group: "common",
              ownerKind: "otherCopy",
              ownerLabel: "Hodoku",
              canDirectClaim: true,
            },
          ],
        }}
        passwordsBase={[]}
        passwordsPath="C:\\Data\\archive-passwords.txt"
        onSaveSettings={vi.fn(async () => {})}
        onSavePasswords={async () => true}
        onRefreshFileAssociations={vi.fn()}
        onReapplyFileAssociations={onReapplyFileAssociations}
        onOpenDefaultApps={onOpenDefaultApps}
        onOpenDataFolder={vi.fn()}
        onOpenPasswordsFolder={vi.fn()}
        onOpenWhatsNew={vi.fn()}
      />,
    );

    expect(screen.getByRole("alert")).toHaveTextContent(
      "Currently registered to another copy: C:\\Installed\\Hodoku.exe",
    );
    fireEvent.click(screen.getByRole("button", { name: "Use This Copy" }));
    expect(onReapplyFileAssociations).toHaveBeenCalledTimes(1);
    const button = screen.getByRole("button", { name: "Open Windows Default Apps" });
    expect(button).toBeEnabled();
    fireEvent.click(button);
    expect(onOpenDefaultApps).toHaveBeenCalledTimes(1);
  });
});

describe("QueueSection grouping", () => {
  it("renders collapsible status groups and hides headers for a single group", () => {
    const doneJob = baseJob({
      id: 2,
      name: "Done.zip",
      status: {
        kind: "done",
        placed: "D:\\Done",
        files: 1,
        bytes: 100,
        skipped: [],
        deleted: false,
        passwordUsed: false,
      },
    });
    const noop = vi.fn();
    const { rerender } = render(
      <QueueSection
        jobs={[baseJob({ id: 1, name: "Active.zip" }), doneJob]}
        hasExtracting
        hasPaused={false}
        hasFinished
        onAddArchives={noop}
        onPauseAll={noop}
        onResumeAll={noop}
        onClearFinished={noop}
        onPause={noop}
        onResume={noop}
        onCancel={noop}
        onRetry={noop}
        onRemove={noop}
        onOpenFolder={noop}
        onSubmitPassword={noop}
        onResolveConflict={noop}
      />,
    );

    expect(screen.getByRole("button", { name: /Extracting/i })).toHaveAttribute(
      "aria-expanded",
      "true",
    );
    const finishedHeader = screen.getByRole("button", { name: /^Finished/i });
    expect(finishedHeader).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("Done.zip")).not.toBeInTheDocument();

    fireEvent.click(finishedHeader);
    expect(finishedHeader).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Done.zip")).toBeInTheDocument();

    rerender(
      <QueueSection
        jobs={[doneJob]}
        hasExtracting={false}
        hasPaused={false}
        hasFinished
        onAddArchives={noop}
        onPauseAll={noop}
        onResumeAll={noop}
        onClearFinished={noop}
        onPause={noop}
        onResume={noop}
        onCancel={noop}
        onRetry={noop}
        onRemove={noop}
        onOpenFolder={noop}
        onSubmitPassword={noop}
        onResolveConflict={noop}
      />,
    );
    expect(screen.queryByRole("button", { name: /^Finished/i })).not.toBeInTheDocument();
    expect(screen.getByText("Done.zip")).toBeInTheDocument();
  });
});

describe("Hodoku Dev", () => {
  afterEach(() => window.history.replaceState(null, "", "/"));

  it("shows the Dev pill and leaves out what it never changes in Windows", async () => {
    window.history.replaceState(null, "", "/?dev");
    vi.resetModules();
    const { App: DevApp } = await import("./App");
    render(<DevApp />);
    expect(await screen.findByText("Dev")).toHaveClass("fui-dev-pill");
    fireEvent.click(screen.getByRole("button", { name: "Settings" }));
    expect(await screen.findByText(/never adds right-click entries/)).toBeInTheDocument();
    expect(screen.queryByText("Context Menu")).not.toBeInTheDocument();
  });
});
