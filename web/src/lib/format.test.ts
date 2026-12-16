import { beforeAll, describe, expect, it } from "vitest";
import { i18n } from "@/i18n";
import { formatRelative } from "./format";

describe("formatRelative", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  it("picks the largest whole unit", () => {
    const now = 1_000_000_000_000;
    expect(formatRelative(now - 3 * 60_000, now)).toBe("3 minutes ago");
    expect(formatRelative(now + 2 * 3600_000, now)).toBe("in 2 hours");
    expect(formatRelative(now, now)).toBe("now");
    expect(formatRelative(now - 86_400_000, now)).toBe("yesterday");
  });
});
