import type { Schemas } from "@/api/client";

export type Lockout = Schemas["LockoutView"];
export type AlertRow = Schemas["AlertRow"];

/** What a lockout key (docs/05 §4.6) is about. */
export type LockoutSubject =
  | { kind: "admin_login"; ip: string }
  | { kind: "sync_ip"; ip: string }
  | { kind: "sync_login"; login: string; ip: string }
  | { kind: "other"; key: string };

export function lockoutSubject(key: string): LockoutSubject {
  const colon = key.indexOf(":");
  const prefix = colon < 0 ? "" : key.slice(0, colon);
  const rest = colon < 0 ? key : key.slice(colon + 1);
  if (prefix === "admin_login") return { kind: "admin_login", ip: rest };
  if (prefix === "sync_ip") return { kind: "sync_ip", ip: rest };
  if (prefix === "sync_login") {
    // Logins never contain `@`; the address may (it does not today).
    const at = rest.indexOf("@");
    if (at > 0) return { kind: "sync_login", login: rest.slice(0, at), ip: rest.slice(at + 1) };
  }
  return { kind: "other", key };
}

/** Whole minutes left, at least one while still locked. */
export function minutesLeft(until: number, now: number): number {
  return Math.max(1, Math.ceil((until - now) / 60_000));
}

/** Lockouts still in force, soonest to lift first. */
export function activeLockouts(lockouts: Lockout[], now: number): Lockout[] {
  return lockouts.filter((lockout) => lockout.until > now).sort((a, b) => a.until - b.until);
}

/** Lockouts that keep the device with `login` out, longest first. */
export function deviceLockouts(lockouts: Lockout[], login: string, now: number): Lockout[] {
  return activeLockouts(lockouts, now)
    .filter((lockout) => {
      const subject = lockoutSubject(lockout.key);
      return subject.kind === "sync_login" && subject.login === login;
    })
    .reverse();
}

/** IDs of devices with an open "token may have leaked" alert. */
export function leakedDevices(alerts: AlertRow[]): Set<string> {
  return new Set(
    alerts
      .filter(
        (alert) =>
          alert.kind === "token_suspected_leak" &&
          alert.target_kind === "device" &&
          alert.target_id &&
          alert.resolved_at == null,
      )
      .map((alert) => alert.target_id as string),
  );
}
