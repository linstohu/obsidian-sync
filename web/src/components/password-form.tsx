import { zodResolver } from "@hookform/resolvers/zod";
import { useState } from "react";
import { useForm, useWatch } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { z } from "zod";
import { api, call } from "@/api/client";
import { ErrorAlert } from "@/components/error-alert";
import { Button } from "@/components/ui/button";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";

/** Mirrors `MIN_PASSWORD_CHARS` on the server, which has the final say. */
export const MIN_PASSWORD_CHARS = 12;

type Strength = "short" | "fair" | "good" | "strong";

/** A hint only: the server's own check decides. */
export function strength(password: string): Strength {
  const length = [...password].length;
  if (length < MIN_PASSWORD_CHARS) return "short";
  const classes = [/[a-z]/, /[A-Z]/, /\d/, /[^A-Za-z\d]/].filter((re) => re.test(password)).length;
  const score = length + classes * 2 + (password.includes(" ") ? 4 : 0);
  if (score >= 26) return "strong";
  if (score >= 18) return "good";
  return "fair";
}

const LEVEL: Record<Strength, number> = { short: 1, fair: 2, good: 3, strong: 4 };
const COLOR: Record<Strength, string> = {
  short: "bg-destructive",
  fair: "bg-amber-500",
  good: "bg-emerald-500",
  strong: "bg-emerald-600",
};

const schema = z
  .object({
    current: z.string().min(1),
    next: z.string().refine((v) => [...v].length >= MIN_PASSWORD_CHARS, "short"),
    repeat: z.string(),
  })
  .refine((v) => v.next === v.repeat, { path: ["repeat"], message: "mismatch" });
type Values = z.infer<typeof schema>;

export function PasswordForm({ onChanged }: { onChanged: () => void | Promise<void> }) {
  const { t } = useTranslation();
  const [error, setError] = useState<unknown>(null);
  const form = useForm<Values>({
    resolver: zodResolver(schema),
    defaultValues: { current: "", next: "", repeat: "" },
  });
  const next = useWatch({ control: form.control, name: "next" });
  const level = strength(next);
  const errors = form.formState.errors;

  const submit = form.handleSubmit(async (values) => {
    setError(null);
    try {
      await call(
        api.POST("/api/auth/password", {
          body: { current_password: values.current, new_password: values.next },
        }),
      );
      form.reset();
      await onChanged();
    } catch (error) {
      setError(error);
    }
  });

  return (
    <form onSubmit={submit} noValidate className="grid gap-4">
      <FieldGroup>
        <Field data-invalid={!!errors.current}>
          <FieldLabel htmlFor="current-password">{t("password.current")}</FieldLabel>
          <Input
            id="current-password"
            type="password"
            autoComplete="current-password"
            aria-invalid={!!errors.current}
            {...form.register("current")}
          />
          {errors.current && <FieldError>{t("auth.required")}</FieldError>}
        </Field>
        <Field data-invalid={!!errors.next}>
          <FieldLabel htmlFor="new-password">{t("password.new")}</FieldLabel>
          <Input
            id="new-password"
            type="password"
            autoComplete="new-password"
            aria-invalid={!!errors.next}
            aria-describedby="new-password-rule"
            {...form.register("next")}
          />
          {next !== "" && (
            <div className="flex items-center gap-2" aria-live="polite">
              <div className="flex flex-1 gap-1" aria-hidden>
                {[1, 2, 3, 4].map((step) => (
                  <div
                    key={step}
                    className={cn(
                      "h-1 flex-1 rounded-full",
                      step <= LEVEL[level] ? COLOR[level] : "bg-muted",
                    )}
                  />
                ))}
              </div>
              <span className="text-xs text-muted-foreground">
                {t(`password.strength.${level}`)}
              </span>
            </div>
          )}
          <FieldDescription id="new-password-rule">
            {t("password.rule", { min: MIN_PASSWORD_CHARS })}
          </FieldDescription>
        </Field>
        <Field data-invalid={!!errors.repeat}>
          <FieldLabel htmlFor="repeat-password">{t("password.confirm")}</FieldLabel>
          <Input
            id="repeat-password"
            type="password"
            autoComplete="new-password"
            aria-invalid={!!errors.repeat}
            {...form.register("repeat")}
          />
          {errors.repeat && <FieldError>{t("password.mismatch")}</FieldError>}
        </Field>
      </FieldGroup>
      <ErrorAlert error={error} />
      <Button type="submit" disabled={form.formState.isSubmitting} className="justify-self-start">
        {t("password.submit")}
      </Button>
    </form>
  );
}
