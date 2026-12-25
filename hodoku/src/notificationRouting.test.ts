import { describe, expect, it } from "vitest";
import { resolveNotificationTab } from "./notificationRouting";

describe("resolveNotificationTab", () => {
  it("routes known notification targets to their matching tab", () => {
    expect(resolveNotificationTab("extract")).toBe("extract");
    expect(resolveNotificationTab("browse")).toBe("browse");
    expect(resolveNotificationTab("settings")).toBe("settings");
  });

  it("defaults missing or unknown notification targets to extract", () => {
    expect(resolveNotificationTab(null)).toBe("extract");
    expect(resolveNotificationTab(undefined)).toBe("extract");
    expect(resolveNotificationTab("unknown")).toBe("extract");
  });
});
