import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { PasswordPills } from "./PasswordPills";

describe("PasswordPills", () => {
  it("renders plain-text pills preserving exact spaces and # prefixes", () => {
    render(
      <PasswordPills
        passwords={["#hash-pw", " leading-space "]}
        onChange={async () => true}
      />,
    );

    expect(screen.getByText("#hash-pw")).toBeInTheDocument();
    expect(
      screen.getByText((_, node) => node?.tagName === "SPAN" && node.textContent === " leading-space "),
    ).toBeInTheDocument();
  });

  it("prepends new passwords on Enter and moves duplicates to the top", async () => {
    const onChange = vi.fn(async () => true);
    render(
      <PasswordPills passwords={["alpha", "beta", "gamma"]} onChange={onChange} />,
    );

    const input = screen.getByPlaceholderText("Add Password (Enter or Paste Lines)…");
    fireEvent.change(input, { target: { value: "delta" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onChange).toHaveBeenLastCalledWith(["delta", "alpha", "beta", "gamma"]);

    fireEvent.change(input, { target: { value: "gamma" } });
    fireEvent.keyDown(input, { key: "Enter" });
    expect(onChange).toHaveBeenLastCalledWith(["gamma", "alpha", "beta"]);
    await waitFor(() => expect(screen.getByText("Saved")).toBeInTheDocument());
  });

  it("splits multiline pastes into separate entries preserving spaces and # prefixes", () => {
    const onChange = vi.fn(async () => true);
    render(<PasswordPills passwords={["existing"]} onChange={onChange} />);

    const input = screen.getByPlaceholderText("Add Password (Enter or Paste Lines)…");
    fireEvent.paste(input, {
      clipboardData: {
        getData: () => "#one\n\n  two  \r\nthree",
      },
    });
    expect(onChange).toHaveBeenCalledWith(["#one", "  two  ", "three", "existing"]);
  });

  it("deletes immediately on middle-click or hover × click", () => {
    const onChange = vi.fn(async () => true);
    render(<PasswordPills passwords={["one", "two", "three"]} onChange={onChange} />);

    const pillOne = screen.getByText("one").closest("[role='listitem']")!;
    fireEvent(pillOne, new MouseEvent("auxclick", { bubbles: true, cancelable: true, button: 1 }));
    expect(onChange).toHaveBeenLastCalledWith(["two", "three"]);

    fireEvent.click(screen.getByRole("button", { name: "Remove two" }));
    expect(onChange).toHaveBeenLastCalledWith(["one", "three"]);
  });

  it("edits in place on double-click and cancels on Escape or blank", () => {
    const onChange = vi.fn(async () => true);
    render(<PasswordPills passwords={["first", "second"]} onChange={onChange} />);

    const pillFirst = screen.getByText("first").closest("[role='listitem']")!;
    fireEvent.doubleClick(pillFirst);
    const editBox = screen.getByRole("textbox", { name: "Edit Password" });
    fireEvent.change(editBox, { target: { value: "renamed" } });
    fireEvent.keyDown(editBox, { key: "Enter" });
    expect(onChange).toHaveBeenLastCalledWith(["renamed", "second"]);

    const pillSecond = screen.getByText("second").closest("[role='listitem']")!;
    fireEvent.doubleClick(pillSecond);
    const cancelBox = screen.getByRole("textbox", { name: "Edit Password" });
    fireEvent.change(cancelBox, { target: { value: "ignored" } });
    fireEvent.keyDown(cancelBox, { key: "Escape" });
    expect(onChange).toHaveBeenCalledTimes(1);

    fireEvent.doubleClick(screen.getByText("second").closest("[role='listitem']")!);
    const blankBox = screen.getByRole("textbox", { name: "Edit Password" });
    fireEvent.change(blankBox, { target: { value: "   " } });
    fireEvent.keyDown(blankBox, { key: "Enter" });
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it("reorders pills via drag and drop", () => {
    const onChange = vi.fn(async () => true);
    render(<PasswordPills passwords={["first", "second", "third"]} onChange={onChange} />);

    const first = screen.getByText("first").closest("[role='listitem']")!;
    const third = screen.getByText("third").closest("[role='listitem']")!;
    const dataTransfer = {
      effectAllowed: "move",
      setData: vi.fn(),
      getData: vi.fn(() => "0"),
    };

    fireEvent.dragStart(first, { dataTransfer });
    fireEvent.dragOver(third, { dataTransfer });
    fireEvent.drop(third, { dataTransfer });

    expect(onChange).toHaveBeenCalledWith(["second", "third", "first"]);
  });
});
