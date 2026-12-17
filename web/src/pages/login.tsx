import { zodResolver } from "@hookform/resolvers/zod";
import { useQueryClient } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { useState } from "react";
import { useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { z } from "zod";
import { ApiError, api, call } from "@/api/client";
import { meQuery } from "@/auth/session";
import { ErrorAlert } from "@/components/error-alert";
import { LanguageSwitch } from "@/components/language-switch";
import { LogoMark } from "@/components/logo";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Field, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { useCountdown } from "@/lib/use-countdown";

const schema = z.object({
  username: z.string().trim().min(1),
  password: z.string().min(1),
});
type Values = z.infer<typeof schema>;

/** Only same-site paths, so a crafted link cannot send the admin elsewhere. */
export function safeRedirect(target: string | undefined): string {
  if (!target?.startsWith("/") || target.startsWith("//") || target.startsWith("/\\")) return "/";
  return target;
}

export function LoginPage({ redirect }: { redirect: string | undefined }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [error, setError] = useState<unknown>(null);
  const [lockedUntil, setLockedUntil] = useState<number | null>(null);
  const locked = useCountdown(lockedUntil);
  const form = useForm<Values>({
    resolver: zodResolver(schema),
    defaultValues: { username: "", password: "" },
  });

  const submit = form.handleSubmit(async (values) => {
    setError(null);
    try {
      const me = await call(api.POST("/api/auth/login", { body: values }));
      queryClient.setQueryData(meQuery.queryKey, me);
      await navigate({ to: me.must_change_password ? "/password" : safeRedirect(redirect) });
    } catch (error) {
      if (error instanceof ApiError && error.code === "login_locked") {
        setLockedUntil(Date.now() + (error.retryAfter ?? 60) * 1000);
      } else {
        setError(error);
      }
      form.setValue("password", "");
      form.setFocus("password");
    }
  });

  const busy = form.formState.isSubmitting;
  return (
    <div className="auth-backdrop flex min-h-svh flex-col items-center justify-center gap-6 p-6">
      <LogoMark className="size-11 drop-shadow-sm" />
      <Card className="w-full max-w-sm shadow-lg shadow-primary/5">
        <CardHeader>
          <CardTitle role="heading" aria-level={1} className="text-xl">
            {t("auth.title")}
          </CardTitle>
          <CardDescription>{t("auth.subtitle")}</CardDescription>
        </CardHeader>
        <CardContent>
          <form onSubmit={submit} noValidate className="grid gap-4">
            <FieldGroup>
              <Field data-invalid={!!form.formState.errors.username}>
                <FieldLabel htmlFor="username">{t("auth.username")}</FieldLabel>
                <Input
                  id="username"
                  autoComplete="username"
                  autoCapitalize="none"
                  spellCheck={false}
                  autoFocus
                  aria-invalid={!!form.formState.errors.username}
                  {...form.register("username")}
                />
                {form.formState.errors.username && <FieldError>{t("auth.required")}</FieldError>}
              </Field>
              <Field data-invalid={!!form.formState.errors.password}>
                <FieldLabel htmlFor="password">{t("auth.password")}</FieldLabel>
                <Input
                  id="password"
                  type="password"
                  autoComplete="current-password"
                  aria-invalid={!!form.formState.errors.password}
                  {...form.register("password")}
                />
                {form.formState.errors.password && <FieldError>{t("auth.required")}</FieldError>}
              </Field>
            </FieldGroup>
            {locked > 0 ? (
              <p role="alert" className="text-sm text-destructive">
                {t("auth.lockedFor", { seconds: locked })}
              </p>
            ) : (
              <ErrorAlert error={error} />
            )}
            <Button type="submit" disabled={busy || locked > 0}>
              {busy ? t("auth.signingIn") : t("auth.signIn")}
            </Button>
          </form>
        </CardContent>
      </Card>
      <LanguageSwitch />
    </div>
  );
}
