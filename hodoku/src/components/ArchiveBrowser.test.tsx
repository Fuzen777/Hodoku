import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { ArchiveBrowser } from "./ArchiveBrowser";
import type { BrowseArchiveResponse, OpenEntryResponse } from "../types";

const SAMPLE_ARCHIVE: BrowseArchiveResponse = {
  kind: "opened",
  archivePath: "D:\\Archives\\Album.zip",
  name: "Album.zip",
  stem: "Album",
  format: "ZIP",
  folder: "D:\\Archives",
  partsCount: 1,
  sizeBytes: 4096,
  hasEncrypted: false,
  unlocked: true,
  totalFiles: 3,
  totalBytes: 600,
  entries: [
    { index: 0, path: "docs/readme.txt", size: 100, isDir: false, isSymlink: false, encrypted: false },
    { index: 1, path: "docs/sub/notes.md", size: 200, isDir: false, isSymlink: false, encrypted: false },
    { index: 2, path: "cover.png", size: 300, isDir: false, isSymlink: false, encrypted: false },
  ],
};

describe("ArchiveBrowser", () => {
  it("navigates virtual folders, filters, and extracts selected items here", async () => {
    const onBrowseArchive = vi.fn(async () => SAMPLE_ARCHIVE);
    const onExtractSelected = vi.fn(async () => 42);
    const onOpenEntry = vi.fn(
      async (): Promise<OpenEntryResponse> => ({
        kind: "opened",
        path: "C:\\Temp\\readme.txt",
        unlocked: true,
      }),
    );

    render(
      <ArchiveBrowser
        target={{ path: "D:\\Archives\\Album.zip", seq: 1 }}
        defaultPlace="smart"
        defaultDelete={false}
        onBrowseArchive={onBrowseArchive}
        onOpenEntry={onOpenEntry}
        onExtractSelected={onExtractSelected}
        onExtractAll={vi.fn(async () => {})}
        onPickArchive={async () => null}
        onPickFolder={async () => null}
        onChooseAnother={vi.fn()}
        onErrorToast={vi.fn()}
      />,
    );

    await screen.findByText("docs");
    expect(screen.getByText("cover.png")).toBeInTheDocument();

    // Double-click virtual folder `docs` to descend.
    fireEvent.doubleClick(screen.getByText("docs"));
    await screen.findByText("readme.txt");
    expect(screen.getByText("sub")).toBeInTheDocument();

    // Filter recursively for `notes`.
    fireEvent.change(screen.getByPlaceholderText("Filter Files…"), {
      target: { value: "notes" },
    });
    expect(screen.getByText("notes.md")).toBeInTheDocument();
    expect(screen.queryByText("readme.txt")).not.toBeInTheDocument();

    // Select `notes.md` and click Extract Selected Here.
    fireEvent.click(screen.getByLabelText("Select notes.md"));
    fireEvent.click(screen.getByRole("button", { name: "Extract Selected Here" }));

    await waitFor(() => {
      expect(onExtractSelected).toHaveBeenCalledWith(
        "D:\\Archives\\Album.zip",
        ["docs/sub/notes.md"],
        "docs",
        "D:\\Archives",
      );
    });
  });

  it("opens a file on double-click and prompts inline when encrypted", async () => {
    const encryptedArchive: BrowseArchiveResponse = {
      ...SAMPLE_ARCHIVE,
      hasEncrypted: true,
      unlocked: false,
      entries: [
        {
          index: 0,
          path: "secret.txt",
          size: 120,
          isDir: false,
          isSymlink: false,
          encrypted: true,
        },
      ],
    };

    const onOpenEntry = vi
      .fn<
        (
          archivePath: string,
          entryIndex: number,
          password?: string,
          saveForFuture?: boolean,
        ) => Promise<OpenEntryResponse>
      >()
      .mockResolvedValueOnce({ kind: "needsPassword", wrongAttempt: false })
      .mockResolvedValueOnce({
        kind: "opened",
        path: "C:\\Temp\\secret.txt",
        unlocked: true,
      });

    render(
      <ArchiveBrowser
        target={{ path: "D:\\Archives\\Album.zip", seq: 1 }}
        defaultPlace="smart"
        defaultDelete={false}
        onBrowseArchive={async () => encryptedArchive}
        onOpenEntry={onOpenEntry}
        onExtractSelected={async () => 1}
        onExtractAll={vi.fn(async () => {})}
        onPickArchive={async () => null}
        onPickFolder={async () => null}
        onChooseAnother={vi.fn()}
        onErrorToast={vi.fn()}
      />,
    );

    await screen.findByText("secret.txt");
    fireEvent.doubleClick(screen.getByText("secret.txt"));

    await screen.findByText("Password Required for secret.txt");
    const saveBox = screen.getByRole("checkbox", { name: /Save for Future/i });
    expect(saveBox).toBeChecked();

    fireEvent.change(screen.getByPlaceholderText("Enter Password"), {
      target: { value: "hunter2" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Unlock" }));

    await waitFor(() => {
      expect(onOpenEntry).toHaveBeenNthCalledWith(
        2,
        "D:\\Archives\\Album.zip",
        0,
        "hunter2",
        true,
      );
    });
  });

  it("shows locked prompt for hidden-header archives and opens after unlocking", async () => {
    const onBrowseArchive = vi
      .fn<
        (
          path: string,
          password?: string,
          saveForFuture?: boolean,
        ) => Promise<BrowseArchiveResponse>
      >()
      .mockResolvedValueOnce({
        kind: "locked",
        archivePath: "D:\\Archives\\Hidden.7z",
        name: "Hidden.7z",
        format: "7-Zip",
        folder: "D:\\Archives",
        partsCount: 1,
        sizeBytes: 1024,
        tried: 0,
        wrongAttempt: false,
      })
      .mockResolvedValueOnce({
        ...SAMPLE_ARCHIVE,
        archivePath: "D:\\Archives\\Hidden.7z",
        name: "Hidden.7z",
        format: "7-Zip",
      });

    render(
      <ArchiveBrowser
        target={{ path: "D:\\Archives\\Hidden.7z", seq: 1 }}
        defaultPlace="smart"
        defaultDelete={false}
        onBrowseArchive={onBrowseArchive}
        onOpenEntry={async () => ({ kind: "opened", path: "", unlocked: true })}
        onExtractSelected={async () => 1}
        onExtractAll={vi.fn(async () => {})}
        onPickArchive={async () => null}
        onPickFolder={async () => null}
        onChooseAnother={vi.fn()}
        onErrorToast={vi.fn()}
      />,
    );

    await screen.findByText("Password Required to Browse");
    fireEvent.change(screen.getByPlaceholderText("Enter Password"), {
      target: { value: "open-sesame" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Unlock" }));

    await screen.findByText("docs");
    expect(onBrowseArchive).toHaveBeenNthCalledWith(
      2,
      "D:\\Archives\\Hidden.7z",
      "open-sesame",
      true,
    );
  });

  it("opens inline Extract All drawer and submits options", async () => {
    const onExtractAll = vi.fn(async () => {});
    render(
      <ArchiveBrowser
        target={{ path: "D:\\Archives\\Album.zip", seq: 1 }}
        defaultPlace="smart"
        defaultDelete={false}
        onBrowseArchive={async () => SAMPLE_ARCHIVE}
        onOpenEntry={async () => ({ kind: "opened", path: "", unlocked: true })}
        onExtractSelected={async () => 1}
        onExtractAll={onExtractAll}
        onPickArchive={async () => null}
        onPickFolder={async () => null}
        onChooseAnother={vi.fn()}
        onErrorToast={vi.fn()}
      />,
    );

    await screen.findByText("docs");
    fireEvent.click(screen.getByRole("button", { name: "Extract All" }));
    fireEvent.click(screen.getByRole("button", { name: "Folder" }));
    fireEvent.click(screen.getByRole("checkbox", { name: /Delete Archive After Extracting/i }));
    fireEvent.click(screen.getByRole("button", { name: "Extract & Delete" }));

    expect(onExtractAll).toHaveBeenCalledWith(
      "D:\\Archives\\Album.zip",
      "archiveFolder",
      true,
      null,
    );
  });
});
