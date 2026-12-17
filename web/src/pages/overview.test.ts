import { describe, expect, it } from "vitest";
import type { Schemas } from "@/api/client";
import { checklistSteps } from "./overview";

const overview = (
  vaults: number,
  devices: number,
  neverSeen: number,
  backup: Schemas["BackupStatus"] = { last_at: null, due: false, reminder_days: 30 },
): Schemas["Overview"] => ({
  health: { control_store: "ok", couchdb: "ok" },
  backup,
  unacknowledged_alerts: 0,
  vaults: {
    total: vaults,
    provisioning: 0,
    ready: vaults,
    disabled: 0,
    resetting: 0,
    deleting: 0,
    failing: 0,
  },
  devices: { total: devices, active: devices, disabled: 0, online: 0, never_seen: neverSeen },
  online_devices: [],
  breaker: { state: "closed", level: 0 },
});

const system = (publicUrl: string, nodeOk = true): Schemas["SystemView"] => ({
  version: "0.1.0",
  config: { sync: { public_url: publicUrl } },
  couchdb: {
    reachable: true,
    version: "3.5.3",
    version_supported: true,
    minimum_version: "3.3",
    node_config: [
      { section: "chttpd", key: "x", expected: "1", actual: nodeOk ? "1" : "0", ok: nodeOk },
    ],
  },
});

const done = (steps: ReturnType<typeof checklistSteps>) =>
  Object.fromEntries(steps.map((step) => [step.key, step.done]));
const t = (key: string, options?: Record<string, unknown>) =>
  options ? `${key} ${JSON.stringify(options)}` : key;

describe("checklistSteps", () => {
  it("follows the counts", () => {
    expect(done(checklistSteps(overview(0, 0, 0), system("https://s"), t))).toEqual({
      system: true,
      vault: false,
      device: false,
      sync: false,
    });
    expect(done(checklistSteps(overview(1, 2, 2), system("https://s"), t)).sync).toBe(false);
    expect(done(checklistSteps(overview(1, 2, 1), system("https://s"), t)).sync).toBe(true);
  });

  it("flags plain HTTP and node configuration drift", () => {
    const http = checklistSteps(overview(0, 0, 0), system("http://s"), t)[0];
    expect(http).toMatchObject({ done: false, problem: true, body: "checklist.syncHttp" });
    const drift = checklistSteps(overview(0, 0, 0), system("https://s", false), t)[0];
    expect(drift).toMatchObject({ done: false, problem: true, body: "checklist.systemProblem" });
  });

  it("adds the backup reminder only while it is due", () => {
    const keys = (backup: Schemas["BackupStatus"]) =>
      checklistSteps(overview(1, 1, 0, backup), system("https://s"), t).map((step) => step.key);
    expect(keys({ last_at: null, due: false, reminder_days: 30 })).not.toContain("backup");
    expect(keys({ last_at: 1, due: true, reminder_days: 30 })).toContain("backup");

    const never = checklistSteps(
      overview(1, 1, 0, { last_at: null, due: true, reminder_days: 30 }),
      system("https://s"),
      t,
    ).at(-1);
    expect(never).toMatchObject({
      key: "backup",
      done: false,
      warning: true,
      body: "checklist.backupNever",
      command: "./backup.sh ~/obsync-backups",
    });
    const overdue = checklistSteps(
      overview(1, 1, 0, { last_at: Date.now() - 40 * 86_400_000, due: true, reminder_days: 30 }),
      system("https://s"),
      t,
    ).at(-1);
    expect(overdue?.body).toMatch(/^checklist\.backupOverdue /);
  });

  it("does not call a problem before the system check loaded", () => {
    expect(checklistSteps(overview(0, 0, 0), undefined, t)[0]?.problem).toBe(false);
  });
});
