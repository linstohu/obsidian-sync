import { describe, expect, it } from "vitest";
import { en } from "./en";
import { initialLanguage } from "./index";
import { zhCN } from "./zh-CN";

function keys(value: object, prefix = ""): string[] {
  return Object.entries(value).flatMap(([key, child]) =>
    typeof child === "string" ? [`${prefix}${key}`] : keys(child, `${prefix}${key}.`),
  );
}

function placeholders(text: string): string[] {
  return [...text.matchAll(/\{\{(\w+)\}\}/g)].map((m) => m[1] ?? "").sort();
}

describe("translations", () => {
  it("define the same keys in every language", () => {
    expect(keys(zhCN).sort()).toEqual(keys(en).sort());
  });

  it("use the same placeholders in every language", () => {
    const lookup = (root: object, path: string) =>
      path.split(".").reduce<unknown>((node, key) => (node as Record<string, unknown>)[key], root);
    for (const key of keys(en)) {
      expect(placeholders(lookup(zhCN, key) as string), key).toEqual(
        placeholders(lookup(en, key) as string),
      );
    }
  });

  it("are not empty", () => {
    const values = (root: object): string[] =>
      Object.values(root).flatMap((v) => (typeof v === "string" ? [v] : values(v)));
    for (const value of [...values(en), ...values(zhCN)]) expect(value.trim()).not.toBe("");
  });
});

describe("initialLanguage", () => {
  it("prefers the saved choice, then the browser", () => {
    expect(initialLanguage("en", ["zh-CN"])).toBe("en");
    expect(initialLanguage(null, ["zh-TW", "en"])).toBe("zh-CN");
    expect(initialLanguage("fr", ["fr-FR", "en-GB"])).toBe("en");
    expect(initialLanguage(null, ["de"])).toBe("en");
  });
});
