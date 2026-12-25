import { describe, expect, it } from "vitest";
import { formatBytes, formatEta, formatPercent, formatSpeed } from "./format";

describe("format helpers", () => {
  it("formats byte sizes cleanly", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.50 KB");
    expect(formatBytes(25 * 1024 * 1024)).toBe("25.0 MB");
    expect(formatBytes(200 * 1024 * 1024)).toBe("200 MB");
  });

  it("formats speeds and ETAs", () => {
    expect(formatSpeed(0)).toBe("—");
    expect(formatSpeed(2048)).toBe("2.00 KB/s");
    expect(formatEta(null)).toBe("—");
    expect(formatEta(12.2)).toBe("13s");
    expect(formatEta(125)).toBe("2:05");
    expect(formatEta(3661)).toBe("1:01:01");
  });

  it("formats progress percentages from bytes or files", () => {
    expect(
      formatPercent({ bytesDone: 50, bytesTotal: 200, filesDone: 0, filesTotal: 10 }),
    ).toBe("25%");
    expect(
      formatPercent({ bytesDone: 0, bytesTotal: 0, filesDone: 3, filesTotal: 4 }),
    ).toBe("75%");
    expect(
      formatPercent({ bytesDone: 0, bytesTotal: 0, filesDone: 0, filesTotal: 0 }),
    ).toBe("0%");
  });
});
