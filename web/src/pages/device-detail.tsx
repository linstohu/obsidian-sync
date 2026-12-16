import { zodResolver } from "@hookform/resolvers/zod";
import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { PencilIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { z } from "zod";
import { ApiError, api, call, type Schemas } from "@/api/client";
import { lockoutsQuery, unresolvedAlertsQuery } from "@/api/queries";
import { Confirm } from "@/components/confirm";
import { ConnectionPanel } from "@/components/connection-panel";
import { DevicePresence } from "@/components/device-presence";
import { ErrorAlert } from "@/components/error-alert";
import { HistoryLink } from "@/components/history-link";
import { LiftLockout, LockoutStatus } from "@/components/lockout";
import { PageHeader } from "@/components/page-header";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { formatDateTime, formatRelative } from "@/lib/format";
import { displayText } from "@/lib/rules";
import { deviceLockouts, leakedDevices } from "@/lib/security";
import { useAction } from "@/lib/use-action";
import { useNow } from "@/lib/use-now";
import { describeAgent } from "./account";

type Device = Schemas["DeviceView"];

export const deviceQuery = (id: string) => ({
  queryKey: ["devices", "one", id],
  queryFn: () => call(api.GET("/api/devices/{id}", { params: { path: { id } } })),
});

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid gap-0.5">
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="text-sm break-words">{children}</dd>
    </div>
  );
}

function RenameDialog({ device }: { device: Device }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const form = useForm<{ name: string }>({
    resolver: zodResolver(z.object({ name: displayText })),
    values: { name: device.name },
  });
  const rename = useAction({
    run: (name: string) =>
      call(api.PATCH("/api/devices/{id}", { params: { path: { id: device.id } }, body: { name } })),
    invalidates: [["devices"]],
    quiet: true,
    onSuccess: () => {
      toast.success(t("devices.renamed"));
      setOpen(false);
    },
  });
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button variant="outline">
          <PencilIcon />
          {t("devices.rename")}
        </Button>
      </DialogTrigger>
      <DialogContent>
        <form
          noValidate
          className="grid gap-4"
          onSubmit={form.handleSubmit((values) => rename.mutate(values.name))}
        >
          <DialogHeader>
            <DialogTitle>{t("devices.rename")}</DialogTitle>
          </DialogHeader>
          <FieldGroup>
            <Field data-invalid={!!form.formState.errors.name}>
              <FieldLabel htmlFor="rename-device">{t("devices.name")}</FieldLabel>
              <Input id="rename-device" autoComplete="off" {...form.register("name")} />
            </Field>
          </FieldGroup>
          <ErrorAlert error={rename.error} />
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={rename.isPending}>
              {t("common.save")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function DeviceDetailPage({ deviceId }: { deviceId: string }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const query = useQuery(deviceQuery(deviceId));
  const [rotated, setRotated] = useState<Schemas["DeviceWithConnection"] | null>(null);
  const now = useNow();
  const lockouts = useQuery(lockoutsQuery).data ?? [];
  const leaked = leakedDevices(useQuery(unresolvedAlertsQuery).data?.items ?? []);
  const path = { params: { path: { id: deviceId } } };

  const update = useAction({
    run: (body: Schemas["UpdateDeviceBody"]) =>
      call(api.PATCH("/api/devices/{id}", { ...path, body })),
    invalidates: [["devices"], ["vaults"], ["overview"]],
    onSuccess: (_, body) => {
      if (body.status === "disabled") {
        toast.success(t("devices.disabledToast"), {
          action: { label: t("vaults.undo"), onClick: () => update.mutate({ status: "active" }) },
        });
      } else if (body.status === "active") {
        toast.success(t("devices.enabledToast"));
      } else if (body.access) {
        toast.success(t("devices.accessChanged"));
      }
    },
  });
  const rotate = useAction({
    run: () => call(api.POST("/api/devices/{id}/rotate-token", path)),
    // Rotating resolves a "token may have leaked" alert.
    invalidates: [["devices"], ["alerts"], ["overview"]],
    onSuccess: (result) => setRotated(result),
  });
  const remove = useAction({
    run: () => call(api.DELETE("/api/devices/{id}", path)),
    invalidates: [["devices"], ["vaults"], ["overview"]],
    leaves: true,
    onSuccess: async () => {
      toast.success(t("devices.deleted"));
      await navigate({ to: "/devices", search: {} });
    },
  });

  const back = (
    <Link to="/devices" search={{}} className="text-sm text-muted-foreground hover:underline">
      ← {t("devices.back")}
    </Link>
  );
  if (query.isPending) return <Skeleton className="h-64" />;
  if (query.isError) {
    const gone = query.error instanceof ApiError && query.error.code === "not_found";
    return (
      <div className="grid gap-4">
        {back}
        {gone ? (
          <p className="text-muted-foreground">{t("errors.not_found")}</p>
        ) : (
          <ErrorAlert error={query.error} />
        )}
      </div>
    );
  }
  const device = query.data;

  if (rotated) {
    // docs/06 §3.4: the same screens as steps 2 and 3 of adding a device.
    return (
      <div className="grid gap-6">
        <PageHeader title={`${device.name} · ${t("devices.rotate")}`} />
        <ConnectionPanel connection={rotated.connection} device={rotated.device} />
        <Button variant="outline" className="justify-self-end" onClick={() => setRotated(null)}>
          {t("devices.wizard.done")}
        </Button>
      </div>
    );
  }

  const platform = device.platform
    ? t(`devices.platforms.${device.platform as "other"}`, { defaultValue: device.platform })
    : "—";
  return (
    <div className="grid gap-6">
      {back}
      <PageHeader
        title={device.name}
        description={`${device.vault_name} · ${device.user_name}`}
        actions={
          <>
            <HistoryLink kind="device" id={device.id} />
            <RenameDialog device={device} />
          </>
        }
      />
      <div className="-mt-4">
        <DevicePresence device={device} />
      </div>
      {leaked.has(device.id) && (
        <Alert variant="destructive">
          <AlertTitle>{t("security.leakTitle")}</AlertTitle>
          <AlertDescription className="grid gap-3">
            <p>{t("security.leakBody")}</p>
            <div className="flex flex-wrap gap-2">
              <Confirm
                trigger={
                  <Button size="sm" disabled={rotate.isPending}>
                    {t("devices.rotate")}
                  </Button>
                }
                title={t("devices.rotate")}
                description={t("devices.rotateBody")}
                action={t("devices.rotate")}
                onConfirm={() => rotate.mutate(undefined)}
              />
              {device.status === "active" && (
                <Button
                  size="sm"
                  variant="outline"
                  disabled={update.isPending}
                  onClick={() => update.mutate({ status: "disabled" })}
                >
                  {t("devices.disable")}
                </Button>
              )}
            </div>
          </AlertDescription>
        </Alert>
      )}
      {deviceLockouts(lockouts, device.login, now).length > 0 && (
        <ul className="grid gap-2 rounded-lg border p-4">
          {deviceLockouts(lockouts, device.login, now).map((lockout) => (
            <li key={lockout.key} className="flex flex-wrap items-center justify-between gap-2">
              <LockoutStatus lockout={lockout} now={now} />
              <LiftLockout lockout={lockout} />
            </li>
          ))}
        </ul>
      )}
      <Card>
        <CardContent>
          <dl className="grid grid-cols-2 gap-4 md:grid-cols-3">
            <Fact label={t("devices.login")}>
              <code className="font-mono text-xs">{device.login}</code>
            </Fact>
            <Fact label={t("devices.vault")}>
              <Link
                to="/vaults/$vaultId"
                params={{ vaultId: device.vault_id }}
                className="hover:underline"
              >
                {device.vault_name}
              </Link>
            </Fact>
            <Fact label={t("devices.platform")}>{platform}</Fact>
            <Fact label={t("devices.firstSeen")}>
              {device.first_seen_at ? formatDateTime(device.first_seen_at) : t("common.never")}
            </Fact>
            <Fact label={t("devices.lastSeen")}>
              {device.last_seen_at ? formatRelative(device.last_seen_at) : t("common.never")}
            </Fact>
            <Fact label={t("devices.lastAddress")}>
              <span className="font-mono text-xs">{device.last_ip ?? "—"}</span>
            </Fact>
            <Fact label={t("devices.lastClient")}>
              {describeAgent(device.last_user_agent) ?? "—"}
            </Fact>
            <Fact label={t("devices.tokenRotated")}>{formatDateTime(device.token_rotated_at)}</Fact>
          </dl>
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>{t("vaults.maintenance")}</CardTitle>
        </CardHeader>
        <CardContent className="grid gap-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="text-sm">{t("devices.access")}</span>
            <div className="flex gap-2" role="radiogroup" aria-label={t("devices.access")}>
              {(["read_write", "read_only"] as const).map((value) => (
                <Button
                  key={value}
                  size="sm"
                  role="radio"
                  aria-checked={device.access === value}
                  variant={device.access === value ? "default" : "outline"}
                  disabled={update.isPending}
                  onClick={() => device.access !== value && update.mutate({ access: value })}
                >
                  {value === "read_write" ? t("devices.readWrite") : t("devices.readOnly")}
                </Button>
              ))}
            </div>
          </div>
          <Separator />
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="max-w-prose text-sm text-muted-foreground">{t("devices.disableBody")}</p>
            {device.status === "disabled" ? (
              <Button
                variant="outline"
                disabled={update.isPending}
                onClick={() => update.mutate({ status: "active" })}
              >
                {t("devices.enable")}
              </Button>
            ) : (
              <Button
                variant="outline"
                disabled={update.isPending}
                onClick={() => update.mutate({ status: "disabled" })}
              >
                {t("devices.disable")}
              </Button>
            )}
          </div>
          <Separator />
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="max-w-prose text-sm text-muted-foreground">{t("devices.rotateBody")}</p>
            <Confirm
              trigger={
                <Button variant="outline" disabled={rotate.isPending}>
                  {t("devices.rotate")}
                </Button>
              }
              title={t("devices.rotate")}
              description={t("devices.rotateBody")}
              action={t("devices.rotate")}
              onConfirm={() => rotate.mutate(undefined)}
            />
          </div>
          <Separator />
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="max-w-prose text-sm text-muted-foreground">{t("devices.deleteBody")}</p>
            <Confirm
              trigger={
                <Button variant="destructive" disabled={remove.isPending}>
                  {t("devices.delete")}
                </Button>
              }
              title={t("devices.delete")}
              description={t("devices.deleteBody")}
              action={t("devices.delete")}
              destructive
              onConfirm={() => remove.mutate(undefined)}
            />
          </div>
        </CardContent>
      </Card>
    </div>
  );
}
