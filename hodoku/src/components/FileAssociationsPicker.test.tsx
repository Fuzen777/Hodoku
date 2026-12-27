import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { FileAssociationsStatus } from "../types";
import { FileAssociationsPicker } from "./FileAssociationsPicker";

function sampleStatus(overrides: Partial<FileAssociationsStatus> = {}): FileAssociationsStatus {
  return {
    registered: true,
    ownedByThisCopy: true,
    holderPath: "C:\\Apps\\Hodoku\\Hodoku.exe",
    effectiveExtensions: [".zip", ".7z", ".rar", ".r00"],
    extensions: [
      {
        extension: ".zip",
        group: "common",
        ownerKind: "hodoku",
        ownerLabel: "Hodoku",
        canDirectClaim: false,
      },
      {
        extension: ".7z",
        group: "common",
        ownerKind: "hodokuDirect",
        ownerLabel: "Hodoku",
        canDirectClaim: true,
      },
      {
        extension: ".rar",
        group: "common",
        ownerKind: "other",
        ownerLabel: "Bandizip",
        canDirectClaim: false,
      },
      {
        extension: ".r00",
        group: "common",
        ownerKind: "unclaimed",
        ownerLabel: null,
        canDirectClaim: true,
      },
      {
        extension: ".tar",
        group: "unixCompressed",
        ownerKind: "hodokuDirect",
        ownerLabel: "Hodoku",
        canDirectClaim: true,
      },
      {
        extension: ".gz",
        group: "unixCompressed",
        ownerKind: "unclaimed",
        ownerLabel: null,
        canDirectClaim: true,
      },
      {
        extension: ".cbz",
        group: "comicsAndImages",
        ownerKind: "other",
        ownerLabel: "BandiView",
        canDirectClaim: false,
      },
      {
        extension: ".iso",
        group: "comicsAndImages",
        ownerKind: "other",
        ownerLabel: "Windows",
        canDirectClaim: true,
      },
      {
        extension: ".arj",
        group: "rare",
        ownerKind: "unclaimed",
        ownerLabel: null,
        canDirectClaim: true,
      },
    ],
    ...overrides,
  };
}

describe("FileAssociationsPicker", () => {
  it("renders inline ownership badges and live summary counts", () => {
    render(
      <FileAssociationsPicker
        selectedExtensions={[".zip", ".7z", ".rar"]}
        status={sampleStatus()}
        onChangeExtensions={vi.fn()}
        onRefreshStatus={vi.fn()}
        onOpenDefaultApps={vi.fn()}
      />,
    );

    expect(screen.getByText("2 Active")).toBeInTheDocument();
    expect(screen.getByText("1 Need Windows")).toBeInTheDocument();
    expect(screen.getByText("Hodoku")).toBeInTheDocument();
    expect(screen.getByText("Instant")).toBeInTheDocument();
    expect(screen.getByText("Bandizip")).toBeInTheDocument();
    expect(screen.getByText("No Default")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open Windows Default Apps" })).toBeEnabled();
  });

  it("shows checked unclaimed extensions as amber No Default and includes them in Needs Windows", () => {
    render(
      <FileAssociationsPicker
        selectedExtensions={[".zip", ".rar", ".r00"]}
        status={sampleStatus()}
        onChangeExtensions={vi.fn()}
        onRefreshStatus={vi.fn()}
        onOpenDefaultApps={vi.fn()}
      />,
    );

    expect(screen.getByText("1 Active")).toBeInTheDocument();
    expect(screen.getByText("2 Need Windows")).toBeInTheDocument();
    expect(screen.getByText("No Default")).toBeInTheDocument();
    expect(screen.queryByText("Instant")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Needs Windows (2)" }));
    expect(screen.queryByRole("checkbox", { name: /\.zip/i })).not.toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: /\.rar/i })).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: /\.r00/i })).toBeInTheDocument();
  });

  it("toggles individual extensions and applies Common, Extended, All, and None presets", () => {
    const onChangeExtensions = vi.fn();
    render(
      <FileAssociationsPicker
        selectedExtensions={[".zip", ".rar"]}
        status={sampleStatus()}
        onChangeExtensions={onChangeExtensions}
        onRefreshStatus={vi.fn()}
        onOpenDefaultApps={vi.fn()}
      />,
    );

    fireEvent.click(screen.getByRole("checkbox", { name: /\.7z/i }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([".7z", ".rar", ".zip"]);

    fireEvent.click(screen.getByRole("button", { name: "Common" }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([".7z", ".r00", ".rar", ".zip"]);

    fireEvent.click(screen.getByRole("button", { name: "Extended" }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([
      ".7z",
      ".gz",
      ".r00",
      ".rar",
      ".tar",
      ".zip",
    ]);

    fireEvent.click(screen.getByRole("button", { name: "All" }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([
      ".7z",
      ".arj",
      ".cbz",
      ".gz",
      ".iso",
      ".r00",
      ".rar",
      ".tar",
      ".zip",
    ]);

    fireEvent.click(screen.getByRole("button", { name: "None" }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([]);
  });

  it("filters to Needs Windows across Common, Unix, and extra groups and hides filter when zero pending", () => {
    const { rerender } = render(
      <FileAssociationsPicker
        selectedExtensions={[".zip", ".rar", ".gz", ".cbz"]}
        status={sampleStatus()}
        onChangeExtensions={vi.fn()}
        onRefreshStatus={vi.fn()}
        onOpenDefaultApps={vi.fn()}
      />,
    );

    const filterBtn = screen.getByRole("button", { name: "Needs Windows (3)" });
    fireEvent.click(filterBtn);

    expect(screen.queryByRole("checkbox", { name: /\.zip/i })).not.toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: /\.rar/i })).toBeInTheDocument();
    // Auto-surfaces checked .gz (Unix & Compressed) and .cbz (Comics & Disk Images).
    expect(screen.getByRole("checkbox", { name: /\.gz/i })).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: /\.cbz/i })).toBeInTheDocument();
    expect(screen.getByText("BandiView")).toBeInTheDocument();

    rerender(
      <FileAssociationsPicker
        selectedExtensions={[".zip", ".7z"]}
        status={sampleStatus()}
        onChangeExtensions={vi.fn()}
        onRefreshStatus={vi.fn()}
        onOpenDefaultApps={vi.fn()}
      />,
    );
    expect(screen.queryByRole("button", { name: /Needs Windows/i })).not.toBeInTheDocument();
  });

  it("expands More Formats with per-group Select All and Clear toggles, calls Refresh, and disables Open Windows Default Apps when none selected", () => {
    const onChangeExtensions = vi.fn();
    const onRefreshStatus = vi.fn();
    const { rerender } = render(
      <FileAssociationsPicker
        selectedExtensions={[".zip"]}
        status={sampleStatus()}
        onChangeExtensions={onChangeExtensions}
        onRefreshStatus={onRefreshStatus}
        onOpenDefaultApps={vi.fn()}
      />,
    );

    expect(screen.queryByRole("checkbox", { name: /\.arj/i })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /More Formats \(5\)/i }));
    expect(screen.getByText("Unix & Compressed")).toBeInTheDocument();
    expect(screen.getByText("Comics & Disk Images")).toBeInTheDocument();
    expect(screen.getByText("Rare & Legacy")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Select All Unix & Compressed" }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([".gz", ".tar", ".zip"]);

    rerender(
      <FileAssociationsPicker
        selectedExtensions={[".gz", ".tar", ".zip"]}
        status={sampleStatus()}
        onChangeExtensions={onChangeExtensions}
        onRefreshStatus={onRefreshStatus}
        onOpenDefaultApps={vi.fn()}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Clear Unix & Compressed" }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([".zip"]);

    fireEvent.click(screen.getByRole("checkbox", { name: /\.arj/i }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([".arj", ".gz", ".tar", ".zip"]);

    fireEvent.click(screen.getByRole("button", { name: "Refresh Windows Default Status" }));
    expect(onRefreshStatus).toHaveBeenCalledTimes(1);

    rerender(
      <FileAssociationsPicker
        selectedExtensions={[]}
        status={sampleStatus({ registered: false })}
        onChangeExtensions={onChangeExtensions}
        onRefreshStatus={onRefreshStatus}
        onOpenDefaultApps={vi.fn()}
      />,
    );
    expect(screen.getByRole("button", { name: "Open Windows Default Apps" })).toBeDisabled();
    expect(
      screen.getByText(/Not registered — pick formats below or click Common\./i),
    ).toBeInTheDocument();
  });
});
