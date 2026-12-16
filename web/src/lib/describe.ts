import type { Schemas } from "@/api/client";
import { i18n } from "@/i18n";

// Lookups by a key that is only known at run time.
const translate = (key: string, values?: object): string =>
  (i18n.t as unknown as (key: string, values?: object) => string)(key, values);

/** Localised title of an alert, by its kind. */
export function alertTitle(kind: string): string {
  const key = `alertKinds.${kind}`;
  return i18n.exists(key) ? translate(key) : translate("alertKinds.unknown", { kind });
}

function detailSubject(detail: string | null | undefined): string {
  if (!detail) return "";
  try {
    const parsed = JSON.parse(detail) as Record<string, unknown>;
    for (const field of ["name", "username", "login"]) {
      if (typeof parsed[field] === "string") return parsed[field];
    }
  } catch {
    // Not JSON; nothing to show.
  }
  return "";
}

/** One line for an audit entry, e.g. "Vault Notes created". */
export function auditSentence(row: Schemas["AuditRow"]): string {
  const key = `auditActions.${row.action.replaceAll(".", "_")}`;
  if (!i18n.exists(key)) return translate("auditActions.unknown", { action: row.action });
  return translate(key, { subject: detailSubject(row.detail) })
    .replace(/\s+/g, " ")
    .trim();
}

/** Localised cause while obsync is not ready, by its stable code. */
export function notReadyReason(code: string): string {
  const key = `notReady.${code}`;
  return i18n.exists(key) ? translate(key) : translate("notReady.unknown", { code });
}

export function actorLabel(kind: string): string {
  const key = `actors.${kind}`;
  return i18n.exists(key) ? translate(key) : kind;
}

export function severityLabel(severity: string): string {
  const key = `severity.${severity}`;
  return i18n.exists(key) ? translate(key) : severity;
}

/** File sizes recorded in a `vault.compacted` audit entry. */
export function compactionSizes(
  detail: string | null | undefined,
): { before: number; after: number } | null {
  if (!detail) return null;
  try {
    const parsed = JSON.parse(detail) as Record<string, unknown>;
    const before = parsed.file_size_before;
    const after = parsed.file_size_after;
    return typeof before === "number" && typeof after === "number" ? { before, after } : null;
  } catch {
    return null;
  }
}
