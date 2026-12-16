import { beforeAll, describe, expect, it } from "vitest";
import type { Schemas } from "@/api/client";
import { i18n } from "@/i18n";
import { alertTitle, auditSentence, compactionSizes, notReadyReason } from "./describe";

const row = (action: string, detail: object | null): Schemas["AuditRow"] => ({
  id: "1",
  ts: 0,
  action,
  actor_kind: "admin",
  detail: detail && JSON.stringify(detail),
});

describe("describe", () => {
  beforeAll(() => i18n.changeLanguage("en"));

  it("names why obsync is not ready, also for codes it does not know", () => {
    expect(notReadyReason("couchdb_refused")).toBe("Nothing is listening at the CouchDB address.");
    expect(notReadyReason("couchdb_new_kind")).toBe("Unknown cause (couchdb_new_kind).");
  });

  it("names the subject of audit entries", () => {
    expect(auditSentence(row("vault.created", { user: "alice", name: "Notes" }))).toBe(
      "Vault Notes created",
    );
    expect(auditSentence(row("admin.deleted", { username: "bob" }))).toBe(
      "Administrator bob deleted",
    );
    expect(auditSentence(row("device.token_rotated", null))).toBe("Device token rotated");
    expect(auditSentence(row("system.audit_purged", { deleted: 3, before: 0 }))).toBe(
      "Old audit entries removed",
    );
    expect(auditSentence(row("system.started", { version: "0.1.0", access: "private" }))).toBe(
      "obsync started",
    );
  });

  it("falls back for unknown actions and kinds", () => {
    expect(auditSentence(row("something.new", null))).toBe("something.new");
    expect(alertTitle("reconcile_failed")).toBe("Vault setup or upkeep failed");
    expect(alertTitle("brand_new")).toBe("Alert: brand_new");
  });
});

describe("compaction sizes", () => {
  it("reads the sizes and ignores anything else", () => {
    expect(compactionSizes('{"file_size_before":41268,"file_size_after":33082}')).toEqual({
      before: 41268,
      after: 33082,
    });
    expect(compactionSizes('{"file_size_before":null,"file_size_after":1}')).toBeNull();
    expect(compactionSizes("not json")).toBeNull();
    expect(compactionSizes(null)).toBeNull();
  });
});
