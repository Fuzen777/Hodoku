import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { JobRow } from "./components/JobRow";
import { StagedPanel } from "./components/StagedPanel";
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

    fireEvent.click(screen.getByRole("checkbox", { name: /Apply to All/i }));
    fireEvent.click(screen.getByRole("button", { name: "Keep Both" }));
    expect(onResolveConflict).toHaveBeenCalledWith(1, "keepBoth", true);
  });
});
