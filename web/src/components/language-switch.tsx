import { GlobeIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { setLanguage } from "@/i18n";
import { LANGUAGES, type Language } from "@/i18n/resources";

/** A compact language picker for pages without the account menu. */
export function LanguageSwitch() {
  const { t, i18n } = useTranslation();
  return (
    <Select value={i18n.language} onValueChange={(value) => setLanguage(value as Language)}>
      <SelectTrigger
        size="sm"
        aria-label={t("language.label")}
        className="border-transparent bg-transparent text-muted-foreground shadow-none hover:bg-accent hover:text-accent-foreground dark:bg-transparent"
      >
        <GlobeIcon aria-hidden />
        <SelectValue />
      </SelectTrigger>
      <SelectContent position="popper" align="end">
        {LANGUAGES.map((language) => (
          <SelectItem key={language} value={language}>
            {t(`language.${language}`)}
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
