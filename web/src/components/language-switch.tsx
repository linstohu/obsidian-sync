import { useTranslation } from "react-i18next";
import { setLanguage } from "@/i18n";
import { LANGUAGES, type Language } from "@/i18n/resources";

export function LanguageSwitch() {
  const { t, i18n } = useTranslation();
  return (
    <label className="flex items-center gap-2 text-sm">
      <span className="text-muted-foreground">{t("language.label")}</span>
      <select
        className="rounded-md border border-input bg-background px-2 py-1"
        value={i18n.language}
        onChange={(event) => setLanguage(event.target.value as Language)}
      >
        {LANGUAGES.map((language) => (
          <option key={language} value={language}>
            {t(`language.${language}`)}
          </option>
        ))}
      </select>
    </label>
  );
}
