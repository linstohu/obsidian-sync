import { describe, expect, it } from "vitest";
import { safeRedirect } from "./login";

describe("safeRedirect", () => {
  it("keeps same-site paths", () => {
    expect(safeRedirect("/vaults?state=ready")).toBe("/vaults?state=ready");
    expect(safeRedirect("/settings/account")).toBe("/settings/account");
  });

  it("refuses anything that could leave the console", () => {
    for (const target of [
      undefined,
      "",
      "https://evil.example",
      "//evil.example",
      "/\\evil.example",
      "javascript:alert(1)",
    ]) {
      expect(safeRedirect(target), String(target)).toBe("/");
    }
  });
});
