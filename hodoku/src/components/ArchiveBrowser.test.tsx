import { StrictMode } from "react";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { ContextMenuProvider } from "@fuzen/ui/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ArchiveBrowser } from "./ArchiveBrowser";
import type { BrowseArchiveResponse, DirectoryListing, FsPlace, OpenEntryResponse } from "../types";

function renderWithMenu(ui: React.ReactElement) {
  return render(<ContextMenuProvider>{ui}</ContextMenuProvider>);
}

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
    {
      index: 0,
      path: "docs/readme.txt",
      size: 100,
      packedSize: 45,
      modifiedMs: 1734700000000,
      method: "Deflate",
      crc: "DEADBEEF",
      isDir: false,
      isSymlink: false,
      encrypted: false,
    },
    {
      index: 1,
      path: "docs/sub/notes.md",
      size: 200,
      packedSize: 120,
      method: "Deflate",
      crc: "12345678",
      isDir: false,
      isSymlink: false,
      encrypted: false,
    },
    {
      index: 2,
      path: "cover.png",
      size: 300,
      packedSize: 285,
      method: "Store",
      crc: "AABBCCDD",
      isDir: false,
      isSymlink: false,
      encrypted: false,
    },
  ],
};

describe("ArchiveBrowser", () => {
  beforeEach(() => {
    const saved = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => saved.get(key) ?? null,
      setItem: (key: string, value: string) => saved.set(key, value),
      removeItem: (key: string) => saved.delete(key),
    });
    localStorage.setItem("hodoku.browse.prefs.v1", JSON.stringify({ viewMode: "list", groupByType: false }));
  });
  afterEach(() => { vi.unstubAllGlobals(); });
  it("selects just staged archives in the first folder and preserves Back", async () => {
    const path = "D:\\Packs";
    const props = {
      defaultPlace: "smart" as const, defaultDelete: false,
      onBrowseArchive: async () => SAMPLE_ARCHIVE,
      onOpenEntry: vi.fn(), onExtractSelected: vi.fn(), onExtractAll: vi.fn(),
      onPickArchive: vi.fn(), onPickFolder: vi.fn(), onChooseAnother: vi.fn(), onErrorToast: vi.fn(),
      onListDirectory: async () => ({
        path, parent: "D:\\", entries: ["one.zip", "two.zip"].map((name) => ({
          path: path + "\\" + name, name, kind: "archive" as const, partsCount: 1, format: "ZIP",
        })),
      }),
    };
    const browser = (target: React.ComponentProps<typeof ArchiveBrowser>["target"]) =>
      <ContextMenuProvider><ArchiveBrowser {...props} target={target} /></ContextMenuProvider>;
    const { rerender } = render(browser({ path: "D:\\Archives\\Album.zip", seq: 1 }));
    await screen.findByText("cover.png");
    rerender(browser({ path, seq: 2, selectedArchives: ["d:\\packs\\ONE.zip", "E:\\two.zip"] }));
    expect(await screen.findByLabelText("Select one.zip")).toBeChecked();
    expect(screen.getByLabelText("Select two.zip")).not.toBeChecked();
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    await screen.findByText("cover.png");
  });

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

    renderWithMenu(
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

    const list = await screen.findByRole("list");
    expect(within(list).getByText("docs")).toBeInTheDocument();
    expect(within(list).getByText("cover.png")).toBeInTheDocument();

    const pane = list.parentElement!;
    Object.defineProperties(pane, { clientWidth: { value: 300 }, clientHeight: { value: 250 } });
    vi.spyOn(pane, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 300, 250));
    const rows = within(list).getAllByRole("listitem");
    rows.forEach((row, i) => vi.spyOn(row, "getBoundingClientRect")
      .mockReturnValue(new DOMRect(0, i * 40, 300, 40)));
    fireEvent.mouseDown(pane, { clientX: 100, clientY: 130 });
    fireEvent.mouseMove(window, { clientX: 20, clientY: 50 });
    expect(screen.getByLabelText("Select cover.png")).toBeChecked();
    expect(screen.getByLabelText("Select docs")).not.toBeChecked();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.getByLabelText("Select cover.png")).not.toBeChecked();

    // Double-click virtual folder `docs` to descend.
    const pathBar = screen.getByRole("navigation", { name: "Browse Path" });
    Object.defineProperties(pathBar, { scrollWidth: { value: 500 }, clientWidth: { value: 200 } });
    fireEvent.doubleClick(within(list).getByText("docs"));
    await within(list).findByText("readme.txt");
    expect(pathBar.scrollLeft).toBe(300);
    fireEvent.wheel(pathBar, { deltaY: -100 });
    expect(pathBar.scrollLeft).toBe(200);
    expect(pathBar.style.maskImage).toContain("transparent");
    expect(within(list).getByText("sub")).toBeInTheDocument();

    fireEvent.doubleClick(list.parentElement!);
    await within(list).findByText("cover.png");
    fireEvent.doubleClick(within(list).getByText("docs"));
    await within(list).findByText("readme.txt");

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

    renderWithMenu(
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

    renderWithMenu(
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

    const list = await screen.findByRole("list");
    expect(within(list).getByText("docs")).toBeInTheDocument();
    expect(onBrowseArchive).toHaveBeenNthCalledWith(
      2,
      "D:\\Archives\\Hidden.7z",
      "open-sesame",
      true,
    );
  });

  it("opens inline Extract All drawer and submits options", async () => {
    const onExtractAll = vi.fn(async () => {});
    renderWithMenu(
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

    const list = await screen.findByRole("list");
    expect(within(list).getByText("docs")).toBeInTheDocument();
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

  it("defaults to grouped Tiles with sorting and retains Grid and Details", async () => {
    localStorage.removeItem("hodoku.browse.prefs.v1");
    renderWithMenu(
      <ArchiveBrowser
        target={{ path: "D:\\Archives\\Album.zip", seq: 1 }}
        defaultPlace="smart"
        defaultDelete={false}
        onBrowseArchive={async () => SAMPLE_ARCHIVE}
        onOpenEntry={async () => ({ kind: "opened", path: "", unlocked: true })}
        onExtractSelected={async () => 1}
        onExtractAll={vi.fn(async () => {})}
        onPickArchive={async () => null}
        onPickFolder={async () => null}
        onChooseAnother={vi.fn()}
        onErrorToast={vi.fn()}
      />,
    );

    await screen.findByText("cover.png");
    fireEvent.click(screen.getByText("cover.png"));
    expect(screen.getByText("AABBCCDD")).toBeInTheDocument();
    expect(screen.getByText("Store")).toBeInTheDocument();
    expect(screen.getByText("95%")).toBeInTheDocument();

    expect(screen.getByText("Images (1)")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Tiles View" })).toHaveAttribute("aria-pressed", "true");
    fireEvent.click(screen.getByRole("button", { name: "Sort By" }));
    fireEvent.click(await screen.findByRole("menuitem", { name: "Size" }));
    expect(JSON.parse(localStorage.getItem("hodoku.browse.prefs.v1")!).sortKey).toBe("size");
    fireEvent.click(screen.getByRole("button", { name: "Group by Type" }));
    expect(screen.queryByText("Images (1)")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Grid View" }));
    expect(screen.getByRole("button", { name: "Grid View" })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  it("browses Windows folders and extracts archives via right-click context menu", async () => {
    const places: FsPlace[] = [
      { label: "Downloads", path: "C:\\Users\\Demo\\Downloads", kind: "quickAccess" },
    ];
    const listing: DirectoryListing = {
      path: "C:\\Users\\Demo\\Downloads",
      parent: "C:\\Users\\Demo",
      entries: [
        {
          name: "Subdir",
          path: "C:\\Users\\Demo\\Downloads\\Subdir",
          kind: "folder",
          partsCount: 0,
        },
        {
          name: "Bundle.zip",
          path: "C:\\Users\\Demo\\Downloads\\Bundle.zip",
          kind: "archive",
          format: "ZIP",
          partsCount: 1,
          sizeBytes: 2048,
          modifiedMs: 1734700000000,
        },
      ],
    };
    const onExtractFolderArchives = vi.fn();

    renderWithMenu(
      <ArchiveBrowser
        target={null}
        defaultPlace="smart"
        defaultDelete={false}
        onBrowseArchive={async () => SAMPLE_ARCHIVE}
        onOpenEntry={async () => ({ kind: "opened", path: "", unlocked: true })}
        onExtractSelected={async () => 1}
        onExtractAll={vi.fn(async () => {})}
        onPickArchive={async () => null}
        onPickFolder={async () => null}
        onChooseAnother={vi.fn()}
        onErrorToast={vi.fn()}
        onListPlaces={async () => places}
        onListDirectory={async () => listing}
        onExtractFolderArchives={onExtractFolderArchives}
        onRevealInExplorer={async () => {}}
      />,
    );

    const archiveRow = await screen.findByText("Bundle.zip");
    fireEvent.contextMenu(archiveRow);

    const extractItem = await screen.findByRole("menuitem", { name: "Extract Smart" });
    fireEvent.click(extractItem);
    expect(onExtractFolderArchives).toHaveBeenCalledWith(
      ["C:\\Users\\Demo\\Downloads\\Bundle.zip"],
      "smart",
      false,
    );
  });

  it("progressively hides secondary list columns when the center pane narrows", async () => {
    const observers = new Set<ResizeObserverCallback>();
    class MockResizeObserver {
      callback: ResizeObserverCallback;
      constructor(cb: ResizeObserverCallback) {
        this.callback = cb;
      }
      observe() { observers.add(this.callback); }
      unobserve() {}
      disconnect() { observers.delete(this.callback); }
    }
    vi.stubGlobal("ResizeObserver", MockResizeObserver);

    const emitWidth = (width: number) => {
      act(() => {
        observers.forEach((callback) => callback(
          [{ contentRect: { width } } as ResizeObserverEntry],
          {} as ResizeObserver,
        ));
      });
    };

    try {
      renderWithMenu(
        <ArchiveBrowser
          target={{ path: "D:\\Archives\\Album.zip", seq: 1 }}
          defaultPlace="smart"
          defaultDelete={false}
          onBrowseArchive={async () => SAMPLE_ARCHIVE}
          onOpenEntry={async () => ({ kind: "opened", path: "", unlocked: true })}
          onExtractSelected={async () => 1}
          onExtractAll={vi.fn(async () => {})}
          onPickArchive={async () => null}
          onPickFolder={async () => null}
          onChooseAnother={vi.fn()}
          onErrorToast={vi.fn()}
        />,
      );

      await screen.findByText("cover.png");
      emitWidth(700);
      expect(screen.getByRole("button", { name: "Name" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Type" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Size" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Packed" })).toBeInTheDocument();

      emitWidth(500);
      expect(screen.queryByRole("button", { name: "Packed" })).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Type" })).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Size" })).toBeInTheDocument();

      emitWidth(400);
      expect(screen.queryByRole("button", { name: "Type" })).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Size" })).toBeInTheDocument();

      emitWidth(300);
      expect(screen.queryByRole("button", { name: "Size" })).not.toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Name" })).toBeInTheDocument();

      // Header and row grid templates stay aligned.
      const list = screen.getByRole("list");
      const firstRow = within(list).getAllByRole("listitem")[0];
      const headerRow = screen.getByRole("button", { name: "Name" }).parentElement!;
      expect(headerRow.style.gridTemplateColumns).toBe(firstRow.style.gridTemplateColumns);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("does not overwrite a cold-launched archive when slow onListPlaces resolves later", async () => {
    let resolvePlaces!: (places: FsPlace[]) => void;
    const pendingPlaces = new Promise<FsPlace[]>((resolve) => {
      resolvePlaces = resolve;
    });
    const onListDirectory = vi.fn(async () => ({
      path: "C:\\Users\\Demo\\Downloads",
      parent: "C:\\Users\\Demo",
      entries: [],
    }));
    const props = {
      defaultPlace: "smart" as const,
      defaultDelete: false,
      onBrowseArchive: vi.fn(async () => SAMPLE_ARCHIVE),
      onOpenEntry: async (): Promise<OpenEntryResponse> => ({
        kind: "opened",
        path: "",
        unlocked: true,
      }),
      onExtractSelected: async () => 1,
      onExtractAll: vi.fn(async () => {}),
      onPickArchive: async () => null,
      onPickFolder: async () => null,
      onChooseAnother: vi.fn(),
      onErrorToast: vi.fn(),
      onListPlaces: () => pendingPlaces,
      onListDirectory,
    };

    const { rerender } = renderWithMenu(<ArchiveBrowser {...props} target={null} />);
    rerender(
      <ContextMenuProvider>
        <ArchiveBrowser {...props} target={{ path: "D:\\Archives\\Album.zip", seq: 1 }} />
      </ContextMenuProvider>,
    );

    await screen.findByText("cover.png");
    await act(async () => {
      resolvePlaces([
        { label: "Downloads", path: "C:\\Users\\Demo\\Downloads", kind: "quickAccess" },
      ]);
      await pendingPlaces;
    });

    expect(onListDirectory).not.toHaveBeenCalled();
    expect(screen.getByText("cover.png")).toBeInTheDocument();
  });

  it("opens a cold-launched archive reliably under React StrictMode", async () => {
    const onBrowseArchive = vi.fn(async () => SAMPLE_ARCHIVE);
    render(
      <StrictMode>
        <ContextMenuProvider>
          <ArchiveBrowser
            target={{ path: "D:\\Archives\\Album.zip", seq: 1 }}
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
          />
        </ContextMenuProvider>
      </StrictMode>,
    );

    await screen.findByText("cover.png");
    expect(onBrowseArchive).toHaveBeenCalledWith("D:\\Archives\\Album.zip", undefined, undefined);
  });

  it("browses nested archives inline with virtual breadcrumb, outer folder extraction defaults, and Up return", async () => {
    const nestedTempPath =
      "C:\\Users\\Demo\\AppData\\Local\\Temp\\hodoku-view-123\\files\\abc\\Nested.zip";
    const outerArchive: BrowseArchiveResponse = {
      kind: "opened",
      archivePath: "D:\\Archives\\ClutterAndNested.zip",
      name: "ClutterAndNested.zip",
      stem: "ClutterAndNested",
      format: "ZIP",
      folder: "D:\\Archives",
      partsCount: 1,
      sizeBytes: 2048,
      hasEncrypted: false,
      unlocked: true,
      totalFiles: 2,
      totalBytes: 512,
      entries: [
        {
          index: 0,
          path: "sub/Nested.zip",
          size: 400,
          isDir: false,
          isSymlink: false,
          encrypted: false,
        },
        {
          index: 1,
          path: "note.txt",
          size: 112,
          isDir: false,
          isSymlink: false,
          encrypted: false,
        },
      ],
    };
    const innerArchive: BrowseArchiveResponse = {
      kind: "opened",
      archivePath: nestedTempPath,
      name: "Nested.zip",
      stem: "Nested",
      format: "ZIP",
      folder: "C:\\Users\\Demo\\AppData\\Local\\Temp\\hodoku-view-123\\files\\abc",
      partsCount: 1,
      sizeBytes: 400,
      hasEncrypted: false,
      unlocked: true,
      totalFiles: 1,
      totalBytes: 24,
      entries: [
        {
          index: 0,
          path: "inside.txt",
          size: 24,
          isDir: false,
          isSymlink: false,
          encrypted: false,
        },
      ],
    };

    const onBrowseArchive = vi.fn(async (path: string) =>
      path === nestedTempPath ? innerArchive : outerArchive,
    );
    const onOpenEntry = vi.fn(
      async (): Promise<OpenEntryResponse> => ({
        kind: "nestedArchive",
        path: nestedTempPath,
        unlocked: true,
      }),
    );
    const onExtractSelected = vi.fn(async () => 7);
    const onExtractAll = vi.fn(async () => {});

    renderWithMenu(
      <ArchiveBrowser
        target={{ path: "D:\\Archives\\ClutterAndNested.zip", seq: 1 }}
        defaultPlace="smart"
        defaultDelete={true}
        onBrowseArchive={onBrowseArchive}
        onOpenEntry={onOpenEntry}
        onExtractSelected={onExtractSelected}
        onExtractAll={onExtractAll}
        onPickArchive={async () => null}
        onPickFolder={async () => null}
        onChooseAnother={vi.fn()}
        onErrorToast={vi.fn()}
      />,
    );

    const list = await screen.findByRole("list");
    fireEvent.doubleClick(within(list).getByText("sub"));
    await within(list).findByText("Nested.zip");
    fireEvent.doubleClick(within(list).getByText("Nested.zip"));

    await screen.findByText("inside.txt");

    // Virtual breadcrumb anchors at outer archive path and never leaks %TEMP% / hodoku-view.
    const breadcrumb = screen.getByRole("navigation", { name: "Browse Path" });
    expect(within(breadcrumb).getByText("D:\\")).toBeInTheDocument();
    expect(within(breadcrumb).getByText("Archives")).toBeInTheDocument();
    expect(within(breadcrumb).getByText("ClutterAndNested.zip")).toBeInTheDocument();
    expect(within(breadcrumb).getByText("sub")).toBeInTheDocument();
    expect(within(breadcrumb).getByText("Nested.zip")).toBeInTheDocument();
    expect(breadcrumb.textContent).not.toMatch(/temp|hodoku-view/i);

    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal("navigator", { clipboard: { writeText } });
    try {
      const copyButton = screen.getByRole("button", { name: "Copy Path" });
      fireEvent.click(copyButton);
      expect(writeText).toHaveBeenCalledWith("D:\\Archives\\ClutterAndNested.zip");
      fireEvent.contextMenu(copyButton);
      fireEvent.click(await screen.findByRole("menuitem", { name: "Copy Full Breadcrumb Path" }));
      expect(writeText).toHaveBeenLastCalledWith("D:\\Archives\\ClutterAndNested.zip\\sub\\Nested.zip");
    } finally {
      vi.unstubAllGlobals();
    }

    // Extract Selected Here targets outer archive's real disk folder.
    fireEvent.click(screen.getByLabelText("Select inside.txt"));
    fireEvent.click(screen.getByRole("button", { name: "Extract Selected Here" }));
    await waitFor(() => {
      expect(onExtractSelected).toHaveBeenCalledWith(
        nestedTempPath,
        ["inside.txt"],
        null,
        "D:\\Archives",
      );
    });

    // Extract All hides Delete Archive After Extracting and defaults output to outer folder.
    fireEvent.click(screen.getByRole("button", { name: "Extract All" }));
    expect(
      screen.queryByRole("checkbox", { name: /Delete Archive After Extracting/i }),
    ).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Extract" }));
    expect(onExtractAll).toHaveBeenCalledWith(
      nestedTempPath,
      "smart",
      false,
      "D:\\Archives",
    );

    // Up returns cleanly to ClutterAndNested.zip inside `sub`.
    fireEvent.click(screen.getByRole("button", { name: "Up One Level" }));
    await screen.findByText("Nested.zip");
    expect(within(breadcrumb).queryByText("Nested.zip")).not.toBeInTheDocument();
    expect(within(breadcrumb).getByText("ClutterAndNested.zip")).toBeInTheDocument();
    expect(within(breadcrumb).getByText("sub")).toBeInTheDocument();
  });

  it("shows warning banner and disables Extract All for incomplete split archives while allowing Open and Extract Selected", async () => {
    const partialArchive: BrowseArchiveResponse = {
      ...SAMPLE_ARCHIVE,
      archivePath: "D:\\Split\\missing.part1.rar",
      name: "missing.part1.rar",
      stem: "missing",
      format: "RAR",
      folder: "D:\\Split",
      missingPart: "missing.part2.rar",
    };
    const onErrorToast = vi.fn();
    const onExtractSelected = vi.fn(async () => 9);
    const onOpenEntry = vi.fn(async (): Promise<OpenEntryResponse> => {
      throw new Error("its part missing.part2.rar is missing");
    });

    renderWithMenu(
      <ArchiveBrowser
        target={{ path: "D:\\Split\\missing.part1.rar", seq: 1 }}
        defaultPlace="smart"
        defaultDelete={false}
        onBrowseArchive={async () => partialArchive}
        onOpenEntry={onOpenEntry}
        onExtractSelected={onExtractSelected}
        onExtractAll={vi.fn(async () => {})}
        onPickArchive={async () => null}
        onPickFolder={async () => null}
        onChooseAnother={vi.fn()}
        onErrorToast={onErrorToast}
      />,
    );

    await screen.findByText("Incomplete Split Archive");
    expect(screen.getByText(/Missing part missing\.part2\.rar/i)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Extract All" })).toBeDisabled();

    fireEvent.doubleClick(screen.getByText("cover.png"));
    await waitFor(() => {
      expect(onErrorToast).toHaveBeenCalledWith("its part missing.part2.rar is missing");
    });

    fireEvent.click(screen.getByLabelText("Select cover.png"));
    fireEvent.click(screen.getByRole("button", { name: "Extract Selected Here" }));
    await waitFor(() => {
      expect(onExtractSelected).toHaveBeenCalledWith(
        "D:\\Split\\missing.part1.rar",
        ["cover.png"],
        null,
        "D:\\Split",
      );
    });
  });
});
