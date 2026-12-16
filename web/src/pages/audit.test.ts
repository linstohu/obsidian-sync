import { describe, expect, it } from "vitest";
import { groupByDay, validateAuditSearch } from "./audit";
import { flattenConfig } from "./system";

describe("audit search", () => {
  it("keeps known values and drops the rest", () => {
    expect(
      validateAuditSearch({ category: "vault", actor: "robot", period: "30d", extra: 1 }),
    ).toEqual({ category: "vault", period: "30d" });
  });

  it("keeps a target only with both kind and id", () => {
    expect(validateAuditSearch({ target_kind: "vault" })).toEqual({});
    expect(validateAuditSearch({ target_kind: "vault", target_id: "v1" })).toEqual({
      target_kind: "vault",
      target_id: "v1",
    });
  });
});

describe("groupByDay", () => {
  it("starts a group for each day, keeping order", () => {
    const day = 86_400_000;
    const base = Date.UTC(2026, 11, 16, 12);
    const groups = groupByDay([{ ts: base }, { ts: base - 60_000 }, { ts: base - day }]);
    expect(groups.map((group) => group.rows.length)).toEqual([2, 1]);
  });
});

describe("flattenConfig", () => {
  it("turns nested settings into dotted keys", () => {
    expect(flattenConfig({ admin: { listen: "x", cidrs: ["a", "b"], url: null } })).toEqual([
      ["admin.listen", "x"],
      ["admin.cidrs", "a, b"],
      ["admin.url", ""],
    ]);
  });
});
