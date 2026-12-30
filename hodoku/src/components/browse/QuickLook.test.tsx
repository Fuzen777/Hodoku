import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { api } from "../../api";
import { QuickLook } from "./QuickLook";
import { rasterType } from "./previewFormat";

it("requires a manual request, unlocks and renders Shift-JIS as plain text", async () => {
  const load = vi.spyOn(api, "previewEntry").mockRejectedValueOnce("locked")
    .mockResolvedValueOnce(new Uint8Array([0x82, 0xa0]).buffer);
  try {
    render(<QuickLook archivePath="sample.zip" name="test.txt" size={2} index={1} large={false} manual />);
    expect(load).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText("Load Preview"));
    fireEvent.change(await screen.findByLabelText("Preview Password"), { target: { value: "test" } });
    fireEvent.click(screen.getByText("Unlock"));
    expect(await screen.findByText("あ")).toBeInTheDocument();
  } finally {
    load.mockRestore();
  }
});

it("rejects oversized raster headers and active content", () => {
  const data = new ArrayBuffer(24);
  const header = new DataView(data);
  header.setUint32(0, 0x89504e47);
  header.setUint32(12, 0x49484452);
  header.setUint32(16, 1920);
  header.setUint32(20, 1080);
  expect(rasterType(data)).toBe("image/png");
  header.setUint32(20, 99999);
  expect(() => rasterType(data)).toThrow();
  expect(() => rasterType(new TextEncoder().encode("<svg onload='alert()'/>").buffer)).toThrow();
});
