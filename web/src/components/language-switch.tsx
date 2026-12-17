import { ChevronDownIcon, GlobeIcon } from "lucide-react";
import { useId } from "react";
import { useTranslation } from "react-i18next";
import { setLanguage } from "@/i18n";
import { LANGUAGES, type Language } from "@/i18n/resources";

/** A compact language picker for pages without the account menu. */
export function LanguageSwitch() {
  const { t, i18n } = useTranslation();
  const id = useId();
  return (
    <div className="relative flex items-center">
      <label htmlFor={id} className="sr-only">
        {t("language.label")}
      </label>
      <GlobeIcon
        aria-hidden
        className="pointer-events-none absolute left-2.5 size-4 text-muted-foreground"
      />
      <select
        id={id}
        className="h-8 appearance-none rounded-md border border-transparent bg-transparent pr-7 pl-8 text-sm text-muted-foreground outline-none transition-colors hover:bg-accent hover:text-accent-foreground focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50"
        value={i18n.language}
        onChange={(event) => setLanguage(event.target.value as Language)}
      >
        {LANGUAGES.map((language) => (
          <option key={language} value={language}>
            {t(`language.${language}`)}
          </option>
        ))}
      </select>
      <ChevronDownIcon
        aria-hidden
        className="pointer-events-none absolute right-2 size-3.5 text-muted-foreground"
      />
    </div>
  );
}
