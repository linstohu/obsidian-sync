import { describe, expect, it } from "vitest";
import { strength } from "./password-form";

describe("strength", () => {
  it("calls anything under the minimum too short", () => {
    expect(strength("")).toBe("short");
    expect(strength("Abc123!xyz.")).toBe("short");
    // Counted in characters, not UTF-16 units, like the server.
    expect(strength("密码密码密码密码密码密")).toBe("short");
  });

  it("rewards length and variety", () => {
    expect(strength("aaaaaaaaaaaa")).toBe("fair");
    expect(strength("Aaaaaaaaaaa1")).toBe("good");
    expect(strength("correct horse battery")).toBe("strong");
  });
});
