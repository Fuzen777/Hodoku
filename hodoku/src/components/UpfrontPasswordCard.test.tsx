import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { UpfrontPasswordCard } from "./UpfrontPasswordCard";

describe("UpfrontPasswordCard", () => {
  it("lists locked archives, shows countdown, defaults Save for Future checked, and submits/skips", async () => {
    const onSubmit = vi.fn(async () => {});
    const onSkip = vi.fn();
    render(
      <UpfrontPasswordCard
        prompt={{
          lockedJobIds: [1, 2],
          lockedNames: ["SecretA.zip", "SecretB.rar"],
          heldUnlockedCount: 3,
          wrongAttempts: 0,
          timeoutRemainingSecs: 12,
          timeoutTotalSecs: 15,
        }}
        onSubmit={onSubmit}
        onSkip={onSkip}
      />,
    );

    expect(screen.getByText("2 Archives Need a Password")).toBeInTheDocument();
    expect(screen.getByText("SecretA.zip")).toBeInTheDocument();
    expect(screen.getByText("SecretB.rar")).toBeInTheDocument();
    expect(screen.getByText("Starts unlocked in 12s")).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: /Save for Future/i })).toBeChecked();

    fireEvent.change(screen.getByPlaceholderText("Enter Password"), {
      target: { value: "shared-pw" },
    });
    fireEvent.click(screen.getByRole("checkbox", { name: /Save for Future/i }));
    fireEvent.click(screen.getByRole("button", { name: "Unlock" }));

    await waitFor(() => {
      expect(onSubmit).toHaveBeenCalledWith("shared-pw", false);
    });

    fireEvent.click(screen.getByRole("button", { name: "Skip & Start Unlocked" }));
    expect(onSkip).toHaveBeenCalledOnce();
  });
});
