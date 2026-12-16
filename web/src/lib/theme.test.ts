import { describe, expect, it } from "vitest";
import { resolveDark } from "./theme";

describe("theme", () => {
  it("follows the system unless one is picked", () => {
    expect(resolveDark("system", true)).toBe(true);
    expect(resolveDark("system", false)).toBe(false);
    expect(resolveDark("light", true)).toBe(false);
    expect(resolveDark("dark", false)).toBe(true);
  });
});
