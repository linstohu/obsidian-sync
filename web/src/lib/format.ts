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

/** "1.2 MB" in the console's language. */
export function formatBytes(bytes: number | null | undefined): string {
  if (bytes === null || bytes === undefined) return "—";
  const units = ["byte", "kilobyte", "megabyte", "gigabyte", "terabyte"] as const;
  let value = bytes;
  let unit = 0;
  while (value >= 1000 && unit < units.length - 1) {
    value /= 1000;
    unit += 1;
  }
  return new Intl.NumberFormat(i18n.language, {
    style: "unit",
    unit: units[unit],
    unitDisplay: "short",
    maximumFractionDigits: value < 10 && unit > 0 ? 1 : 0,
  }).format(value);
}

/** "Wednesday, 16 December 2026": a heading for one day of entries. */
export function formatDay(ms: number): string {
  return new Intl.DateTimeFormat(i18n.language, { dateStyle: "full" }).format(ms);
}

/** "09:30:12". */
export function formatTime(ms: number): string {
  return new Intl.DateTimeFormat(i18n.language, { timeStyle: "medium" }).format(ms);
}
