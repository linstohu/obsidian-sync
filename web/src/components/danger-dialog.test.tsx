import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import "@/i18n";
import { DangerDialog } from "./danger-dialog";

describe("DangerDialog", () => {
  it("only confirms after the exact name is typed", async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn(() => Promise.resolve());
    render(
      <DangerDialog
        trigger={<button type="button">open</button>}
        title="Delete vault"
        description="Deletes it."
        confirmName="Notes"
        action="Delete"
        busy={false}
        onConfirm={onConfirm}
      />,
    );
    await user.click(screen.getByText("open"));
    const confirm = screen.getByRole<HTMLButtonElement>("button", { name: "Delete" });
    expect(confirm.disabled).toBe(true);
    const input = screen.getByRole("textbox");
    await user.type(input, "notes");
    expect(confirm.disabled).toBe(true);
    await user.clear(input);
    await user.type(input, "Notes");
    expect(confirm.disabled).toBe(false);
    await user.click(confirm);
    expect(onConfirm).toHaveBeenCalledOnce();
  });
});
