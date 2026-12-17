import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { meQuery } from "@/auth/session";
import { LanguageSwitch } from "@/components/language-switch";
import { LogoMark } from "@/components/logo";
import { PasswordForm } from "@/components/password-form";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";

/** Shown after signing in with a generated password; nothing else is reachable. */
export function ForcedPasswordPage() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  return (
    <div className="auth-backdrop flex min-h-svh flex-col items-center justify-center gap-6 p-6">
      <LogoMark className="size-11 drop-shadow-sm" />
      <Card className="w-full max-w-md shadow-lg shadow-primary/5">
        <CardHeader>
          <CardTitle role="heading" aria-level={1} className="text-xl">
            {t("password.forcedTitle")}
          </CardTitle>
          <CardDescription>{t("password.forcedBody")}</CardDescription>
        </CardHeader>
        <CardContent>
          <PasswordForm
            onChanged={async () => {
              await queryClient.invalidateQueries({ queryKey: meQuery.queryKey });
              toast.success(t("password.changed"));
              await navigate({ to: "/" });
            }}
          />
        </CardContent>
      </Card>
      <LanguageSwitch />
    </div>
  );
}
