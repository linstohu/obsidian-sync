import i18next from "i18next";
import { initReactI18next } from "react-i18next";
import { ApiError } from "@/api/client";
import { en } from "./en";
import { LANGUAGES, type Language } from "./resources";
import { zhCN } from "./zh-CN";

const STORAGE_KEY = "obsync.language";

declare module "i18next" {
  interface CustomTypeOptions {
    defaultNS: "translation";
    resources: { translation: typeof en };
  }
}

function isLanguage(value: unknown): value is Language {
  return LANGUAGES.includes(value as Language);
}

/** The saved choice, else the browser's preference, else English. */
export function initialLanguage(
  saved: string | null = localStorage.getItem(STORAGE_KEY),
  preferred: readonly string[] = navigator.languages,
): Language {
  if (isLanguage(saved)) return saved;
  for (const tag of preferred) {
    const lower = tag.toLowerCase();
    if (lower.startsWith("zh")) return "zh-CN";
    if (lower.startsWith("en")) return "en";
  }
  return "en";
}

export function setLanguage(language: Language) {
  localStorage.setItem(STORAGE_KEY, language);
  void i18next.changeLanguage(language);
}

export const i18n = i18next.use(initReactI18next);

void i18n.init({
  resources: { en: { translation: en }, "zh-CN": { translation: zhCN } },
  lng: initialLanguage(),
  fallbackLng: "en",
  supportedLngs: [...LANGUAGES],
  interpolation: { escapeValue: false },
  returnNull: false,
});

i18n.on("languageChanged", (language) => {
  document.documentElement.lang = language;
});
document.documentElement.lang = i18n.language;

/** The localised message for an error; never the server's English text. */
export function errorMessage(error: unknown): string {
  if (!(error instanceof ApiError)) return i18n.t("errors.unknown", { code: "client" });
  const key = `errors.${error.code}`;
  if (!i18n.exists(key)) return i18n.t("errors.unknown", { code: error.code });
  // The key is only known at run time, so its placeholders cannot be typed.
  const translate = i18n.t as unknown as (key: string, values: object) => string;
  return translate(key, { ...error.details, status: error.status });
}
