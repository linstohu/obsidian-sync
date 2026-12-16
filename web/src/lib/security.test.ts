import { describe, expect, it } from "vitest";
import {
  activeLockouts,
  deviceLockouts,
  leakedDevices,
  lockoutSubject,
  minutesLeft,
} from "./security";

const alert = (over: Partial<import("./security").AlertRow>) => ({
  id: "a",
  kind: "token_suspected_leak",
  severity: "warning",
  target_kind: "device",
  target_id: "d1",
  message: "",
  first_at: 0,
  last_at: 0,
  count: 1,
  resolved_at: null,
  acked_at: null,
  acked_by: null,
  ...over,
});

describe("lockouts", () => {
  it("reads every key shape", () => {
    expect(lockoutSubject("admin_login:203.0.113.5")).toEqual({
      kind: "admin_login",
      ip: "203.0.113.5",
    });
    expect(lockoutSubject("sync_ip:2001:db8::1")).toEqual({ kind: "sync_ip", ip: "2001:db8::1" });
    expect(lockoutSubject("sync_login:alice-mac@2001:db8::1")).toEqual({
      kind: "sync_login",
      login: "alice-mac",
      ip: "2001:db8::1",
    });
    expect(lockoutSubject("strange")).toEqual({ kind: "other", key: "strange" });
  });

  it("rounds the time left up and never shows zero", () => {
    expect(minutesLeft(61_000, 0)).toBe(2);
    expect(minutesLeft(1_000, 0)).toBe(1);
    expect(minutesLeft(0, 5_000)).toBe(1);
  });

  it("matches devices by login and drops expired lockouts", () => {
    const lockouts = [
      { key: "sync_login:alice-mac@203.0.113.5", until: 5_000, level: 1 },
      { key: "sync_login:alice-mac@203.0.113.6", until: 9_000, level: 2 },
      { key: "sync_login:alice-mac2@203.0.113.5", until: 9_000, level: 1 },
      { key: "sync_ip:203.0.113.5", until: 9_000, level: 1 },
      { key: "sync_login:alice-mac@203.0.113.7", until: 1_000, level: 1 },
    ];
    expect(deviceLockouts(lockouts, "alice-mac", 2_000).map((l) => l.until)).toEqual([
      9_000, 5_000,
    ]);
    expect(activeLockouts(lockouts, 6_000)).toHaveLength(3);
  });
});

describe("leaked devices", () => {
  it("only counts open leak alerts about devices", () => {
    const leaked = leakedDevices([
      alert({}),
      alert({ target_id: "d2", resolved_at: 1 }),
      alert({ kind: "breaker_open", target_kind: null, target_id: null }),
    ]);
    expect([...leaked]).toEqual(["d1"]);
  });
});
