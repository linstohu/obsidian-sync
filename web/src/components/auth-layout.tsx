import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Credits } from "@/components/credits";
import { LanguageSwitch } from "@/components/language-switch";
import { LogoMark } from "@/components/logo";

/** Sign-in and the forced password change: the brand, one card, the language. */
export function AuthLayout({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  return (
    <div className="auth-backdrop relative flex min-h-svh flex-col items-center justify-center gap-8 p-6 pt-20 pb-16">
      <div className="absolute top-4 right-4">
        <LanguageSwitch />
      </div>
      <div className="flex flex-col items-center gap-3 text-center">
        <LogoMark className="size-12 drop-shadow-md" />
        <div className="grid gap-0.5">
          <p className="font-heading text-2xl font-semibold tracking-[-0.02em]">{t("app.name")}</p>
          <p className="text-sm text-muted-foreground">{t("app.tagline")}</p>
        </div>
      </div>
      {children}
      <Credits className="absolute inset-x-6 bottom-5" />
    </div>
  );
}
