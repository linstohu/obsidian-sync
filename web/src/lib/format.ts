import { i18n } from "@/i18n";

/** Date and time in the console's language, e.g. "16 Dec 2026, 09:30". */
export function formatDateTime(ms: number): string {
  return new Intl.DateTimeFormat(i18n.language, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(ms);
}

const UNITS: [Intl.RelativeTimeFormatUnit, number][] = [
  ["year", 365 * 24 * 3600_000],
  ["month", 30 * 24 * 3600_000],
  ["day", 24 * 3600_000],
  ["hour", 3600_000],
  ["minute", 60_000],
  ["second", 1000],
];

/** "3 minutes ago", "in 2 hours", "now". */
export function formatRelative(ms: number, now: number = Date.now()): string {
  const format = new Intl.RelativeTimeFormat(i18n.language, { numeric: "auto" });
  const delta = ms - now;
  for (const [unit, size] of UNITS) {
    if (Math.abs(delta) >= size || unit === "second") {
      return format.format(Math.round(delta / size), unit);
    }
  }
  return format.format(0, "second");
}
