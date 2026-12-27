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

  it("toggles individual extensions and applies Common, All, and None presets", () => {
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

    fireEvent.click(screen.getByRole("button", { name: "All" }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([
      ".7z",
      ".arj",
      ".cbz",
      ".iso",
      ".r00",
      ".rar",
      ".zip",
    ]);

    fireEvent.click(screen.getByRole("button", { name: "None" }));
    expect(onChangeExtensions).toHaveBeenLastCalledWith([]);
  });

  it("filters to Needs Windows across Common and extra groups and hides filter when zero pending", () => {
    const { rerender } = render(
      <FileAssociationsPicker
        selectedExtensions={[".zip", ".rar", ".cbz"]}
        status={sampleStatus()}
        onChangeExtensions={vi.fn()}
        onRefreshStatus={vi.fn()}
        onOpenDefaultApps={vi.fn()}
      />,
    );

    const filterBtn = screen.getByRole("button", { name: "Needs Windows (2)" });
    fireEvent.click(filterBtn);

    expect(screen.queryByRole("checkbox", { name: /\.zip/i })).not.toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: /\.rar/i })).toBeInTheDocument();
    // Auto-surfaces checked .cbz from Comics & Disk Images without manual expand.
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

  it("expands More Formats, calls Refresh, and disables Open Windows Default Apps when none selected", () => {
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
    fireEvent.click(screen.getByRole("button", { name: /More Formats \(3\)/i }));
    expect(screen.getByText("Comics & Disk Images")).toBeInTheDocument();
    expect(screen.getByText("Rare & Legacy")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("checkbox", { name: /\.arj/i }));
    expect(onChangeExtensions).toHaveBeenCalledWith([".arj", ".zip"]);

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
