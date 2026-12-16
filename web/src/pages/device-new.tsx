import { zodResolver } from "@hookform/resolvers/zod";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { ChevronDownIcon } from "lucide-react";
import { useState } from "react";
import { Controller, useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { z } from "zod";
import { api, call, type Schemas } from "@/api/client";
import { vaultsListQuery } from "@/api/queries";
import { ConnectionPanel } from "@/components/connection-panel";
import { ErrorAlert } from "@/components/error-alert";
import { PageHeader } from "@/components/page-header";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { displayText } from "@/lib/rules";
import { useAction } from "@/lib/use-action";
import { cn } from "@/lib/utils";

export const PLATFORMS = ["iphone", "ipad", "android", "mac", "windows", "linux"] as const;
type Platform = (typeof PLATFORMS)[number] | "other";

const schema = z.object({
  vaultId: z.string().min(1),
  name: displayText,
  platform: z.string(),
  access: z.enum(["read_write", "read_only"]),
  login: z.string().trim(),
});
type Values = z.infer<typeof schema>;

function Steps({ current }: { current: 1 | 2 | 3 }) {
  const { t } = useTranslation();
  const labels = [t("devices.wizard.step1"), t("devices.wizard.step2"), t("devices.wizard.step3")];
  return (
    <ol className="flex flex-wrap gap-2 text-sm">
      {labels.map((label, index) => {
        const step = index + 1;
        return (
          <li
            key={label}
            aria-current={step === current ? "step" : undefined}
            className={cn(
              "flex items-center gap-2 rounded-full border px-3 py-1",
              step === current
                ? "border-primary bg-primary text-primary-foreground"
                : "text-muted-foreground",
            )}
          >
            <span className="tabular-nums">{step}</span>
            {label}
          </li>
        );
      })}
    </ol>
  );
}

function DetailsForm({
  vaultId,
  onCreated,
}: {
  vaultId: string | undefined;
  onCreated: (result: Schemas["DeviceWithConnection"]) => void;
}) {
  const { t } = useTranslation();
  const vaults = useInfiniteQuery(vaultsListQuery());
  const choices = (vaults.data?.pages.flatMap((page) => page.items) ?? []).filter(
    (vault) => vault.state === "ready" || vault.id === vaultId,
  );
  const form = useForm<Values>({
    resolver: zodResolver(schema),
    defaultValues: {
      vaultId: vaultId ?? "",
      name: "",
      platform: "",
      access: "read_write",
      login: "",
    },
  });
  const create = useAction({
    run: (values: Values) =>
      call(
        api.POST("/api/devices", {
          body: {
            vault_id: values.vaultId,
            name: values.name,
            platform: values.platform || null,
            access: values.access,
            login: values.login || null,
          },
        }),
      ),
    invalidates: [["devices"], ["vaults"], ["overview"]],
    quiet: true,
    onSuccess: (result) => onCreated(result),
  });
  const errors = form.formState.errors;
  const platform = form.watch("platform");
  return (
    <Card>
      <CardContent>
        <form
          noValidate
          className="grid gap-6"
          onSubmit={form.handleSubmit((values) => create.mutate(values))}
        >
          <FieldGroup>
            <Field data-invalid={!!errors.vaultId}>
              <FieldLabel htmlFor="device-vault">{t("devices.vault")}</FieldLabel>
              <Controller
                control={form.control}
                name="vaultId"
                render={({ field }) => (
                  <Select value={field.value} onValueChange={field.onChange}>
                    <SelectTrigger
                      id="device-vault"
                      className="w-full max-w-sm"
                      aria-invalid={!!errors.vaultId}
                    >
                      <SelectValue placeholder={t("devices.wizard.pickVault")} />
                    </SelectTrigger>
                    <SelectContent>
                      {choices.map((vault) => (
                        <SelectItem key={vault.id} value={vault.id}>
                          {vault.name} · {vault.user_name}
                        </SelectItem>
                      ))}
                    </SelectContent>
                  </Select>
                )}
              />
            </Field>
            <Field data-invalid={!!errors.name}>
              <FieldLabel htmlFor="device-name">{t("devices.name")}</FieldLabel>
              <Input
                id="device-name"
                autoComplete="off"
                className="max-w-sm"
                aria-invalid={!!errors.name}
                {...form.register("name")}
              />
              <fieldset
                className="flex flex-wrap items-center gap-2"
                aria-label={t("devices.wizard.quickNames")}
              >
                {PLATFORMS.map((value) => (
                  <Button
                    key={value}
                    type="button"
                    size="sm"
                    variant={platform === value ? "default" : "outline"}
                    aria-pressed={platform === value}
                    onClick={() => {
                      form.setValue("platform", value);
                      const name = form.getValues("name").trim();
                      const previous: string[] = PLATFORMS.map((p) => t(`devices.platforms.${p}`));
                      if (name === "" || previous.includes(name)) {
                        form.setValue("name", t(`devices.platforms.${value}`), {
                          shouldValidate: true,
                        });
                      }
                    }}
                  >
                    {t(`devices.platforms.${value}`)}
                  </Button>
                ))}
              </fieldset>
            </Field>
            <Field>
              <FieldLabel>{t("devices.access")}</FieldLabel>
              <Controller
                control={form.control}
                name="access"
                render={({ field }) => (
                  <div className="flex gap-2" role="radiogroup" aria-label={t("devices.access")}>
                    {(["read_write", "read_only"] as const).map((value) => (
                      <Button
                        key={value}
                        type="button"
                        size="sm"
                        role="radio"
                        aria-checked={field.value === value}
                        variant={field.value === value ? "default" : "outline"}
                        onClick={() => field.onChange(value)}
                      >
                        {value === "read_write" ? t("devices.readWrite") : t("devices.readOnly")}
                      </Button>
                    ))}
                  </div>
                )}
              />
            </Field>
          </FieldGroup>
          <Collapsible>
            <CollapsibleTrigger asChild>
              <Button type="button" variant="ghost" size="sm" className="group -ml-2">
                {t("devices.wizard.advanced")}
                <ChevronDownIcon className="transition-transform group-data-[state=open]:rotate-180" />
              </Button>
            </CollapsibleTrigger>
            <CollapsibleContent className="pt-2">
              <Field>
                <FieldLabel htmlFor="device-login">{t("devices.login")}</FieldLabel>
                <Input
                  id="device-login"
                  className="max-w-sm font-mono"
                  autoComplete="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  {...form.register("login")}
                />
                <FieldDescription>{t("devices.wizard.loginHelp")}</FieldDescription>
              </Field>
            </CollapsibleContent>
          </Collapsible>
          <ErrorAlert error={create.error} />
          <Button type="submit" className="justify-self-start" disabled={create.isPending}>
            {t("devices.wizard.create")}
          </Button>
        </form>
      </CardContent>
    </Card>
  );
}

export function NewDevicePage({ vaultId }: { vaultId: string | undefined }) {
  const { t } = useTranslation();
  const [created, setCreated] = useState<Schemas["DeviceWithConnection"] | null>(null);
  const [step, setStep] = useState<1 | 2 | 3>(1);
  return (
    <div className="grid gap-6">
      <PageHeader title={t("devices.wizard.title")} />
      <Steps current={step} />
      {created === null ? (
        <DetailsForm
          vaultId={vaultId}
          onCreated={(result) => {
            setCreated(result);
            setStep(2);
          }}
        />
      ) : (
        <>
          <ConnectionPanel
            connection={created.connection}
            device={created.device}
            onWaiting={() => setStep(3)}
          />
          {step === 3 && (
            <div className="flex flex-wrap justify-end gap-2">
              <Button asChild variant="outline">
                <Link to="/devices/new" search={{ vault: created.device.vault_id }} reloadDocument>
                  {t("devices.wizard.addAnother")}
                </Link>
              </Button>
              <Button asChild>
                <Link to="/devices/$deviceId" params={{ deviceId: created.device.id }}>
                  {t("devices.wizard.done")}
                </Link>
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

export type { Platform };
