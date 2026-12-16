import { useSyncExternalStore } from "react";

/** docs/06 §1.8: follow the system unless the administrator picked one. */
export const THEMES = ["system", "light", "dark"] as const;
export type Theme = (typeof THEMES)[number];

const STORAGE_KEY = "obsync.theme";
const DARK_QUERY = "(prefers-color-scheme: dark)";
const listeners = new Set<() => void>();

function isTheme(value: unknown): value is Theme {
  return THEMES.includes(value as Theme);
}

export function getTheme(): Theme {
  const saved = localStorage.getItem(STORAGE_KEY);
  return isTheme(saved) ? saved : "system";
}

/** Whether `theme` shows dark, given the system preference. */
export function resolveDark(theme: Theme, systemDark: boolean): boolean {
  return theme === "dark" || (theme === "system" && systemDark);
}

function apply() {
  const dark = resolveDark(getTheme(), window.matchMedia(DARK_QUERY).matches);
  const root = document.documentElement;
  root.classList.toggle("dark", dark);
  root.style.colorScheme = dark ? "dark" : "light";
}

export function setTheme(theme: Theme) {
  if (theme === "system") localStorage.removeItem(STORAGE_KEY);
  else localStorage.setItem(STORAGE_KEY, theme);
  apply();
  for (const listener of listeners) listener();
}

/** Applies the theme now and whenever the system preference changes. */
export function startTheme() {
  apply();
  window.matchMedia(DARK_QUERY).addEventListener("change", () => {
    apply();
    for (const listener of listeners) listener();
  });
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The chosen theme and whether the page is dark right now. */
export function useTheme(): { theme: Theme; dark: boolean } {
  const theme = useSyncExternalStore(subscribe, getTheme);
  const dark = useSyncExternalStore(subscribe, () =>
    document.documentElement.classList.contains("dark"),
  );
  return { theme, dark };
}
