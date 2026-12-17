import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import {
  CircleAlertIcon,
  CircleCheckIcon,
  CircleDashedIcon,
  MonitorSmartphoneIcon,
} from "lucide-react";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { api, call, type Schemas } from "@/api/client";
import { openAlertsQuery, overviewQuery, recentAuditQuery, systemQuery } from "@/api/queries";
import { AlertItem } from "@/components/alert-item";
import { ErrorAlert } from "@/components/error-alert";
import { PageHeader } from "@/components/page-header";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { actorLabel, auditSentence } from "@/lib/describe";
import { formatRelative } from "@/lib/format";
import { useAction } from "@/lib/use-action";
import { cn } from "@/lib/utils";
import { CreateVaultDialog } from "./vaults";

type Overview = Schemas["Overview"];
type System = Schemas["SystemView"];

function Section({
  title,
  children,
  className,
}: {
  title: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <Card className={className}>
      <CardHeader>
        <CardTitle>{title}</CardTitle>
      </CardHeader>
      <CardContent>{children}</CardContent>
    </Card>
  );
}

function StatusLine({ ok, label, value }: { ok: boolean; label: string; value: string }) {
  const Icon = ok ? CircleCheckIcon : CircleAlertIcon;
  return (
    <div className="flex items-center gap-2 text-sm">
      <Icon className={cn("size-4", ok ? "text-success" : "text-destructive")} />
      <span>{label}</span>
      <span className="ml-auto text-muted-foreground">{value}</span>
    </div>
  );
}

function Health({ overview }: { overview: Overview }) {
  const { t } = useTranslation();
  const couchOk = overview.health.couchdb === "ok";
  const storeOk = overview.health.control_store === "ok";
  const failing = overview.vaults.failing;
  if (couchOk && storeOk && failing === 0) {
    return (
      <div className="flex items-center gap-2 text-sm">
        <CircleCheckIcon className="size-4 text-success" />
        {t("overview.allGood")}
      </div>
    );
  }
  const state = (ok: boolean) => (ok ? t("overview.ok") : t("overview.unavailable"));
  return (
    <div className="grid gap-2">
      <StatusLine ok={couchOk} label={t("overview.couchdb")} value={state(couchOk)} />
      <StatusLine ok={storeOk} label={t("overview.controlStore")} value={state(storeOk)} />
      <StatusLine
        ok={failing === 0}
        label={t("overview.reconcile")}
        value={failing === 0 ? t("overview.ok") : t("overview.failingVaults", { count: failing })}
      />
    </div>
  );
}

function Totals({ overview }: { overview: Overview }) {
  const { t } = useTranslation();
  const { vaults, devices } = overview;
  return (
    <dl className="grid grid-cols-2 gap-4">
      <div>
        <dt className="text-sm text-muted-foreground">{t("overview.vaults")}</dt>
        <dd className="font-heading text-3xl font-semibold tabular-nums">{vaults.total}</dd>
      </div>
      <div>
        <dt className="text-sm text-muted-foreground">{t("overview.devices")}</dt>
        <dd className="font-heading text-3xl font-semibold tabular-nums">{devices.total}</dd>
        <dd className="text-xs text-muted-foreground">
          {t("overview.devicesOnline", { count: devices.online })}
          {devices.never_seen > 0 &&
            ` · ${t("overview.devicesNeverSeen", { count: devices.never_seen })}`}
        </dd>
      </div>
    </dl>
  );
}

function Alerts() {
  const { t } = useTranslation();
  const alerts = useQuery(openAlertsQuery);
  if (alerts.isPending) return <Skeleton className="h-16" />;
  if (alerts.isError) return <ErrorAlert error={alerts.error} />;
  if (alerts.data.items.length === 0) {
    return <p className="text-sm text-muted-foreground">{t("overview.noAlerts")}</p>;
  }
  return (
    <ul className="grid gap-3">
      {alerts.data.items.map((alert) => (
        <AlertItem key={alert.id} alert={alert} />
      ))}
    </ul>
  );
}

function OnlineDevices({ overview }: { overview: Overview }) {
  const { t } = useTranslation();
  const groups = new Map<string, Schemas["DeviceView"][]>();
  for (const device of overview.online_devices) {
    groups.set(device.vault_name, [...(groups.get(device.vault_name) ?? []), device]);
  }
  if (groups.size === 0) {
    return <p className="text-sm text-muted-foreground">{t("overview.noneOnline")}</p>;
  }
  return (
    <div className="grid gap-4">
      {[...groups].map(([vault, devices]) => (
        <div key={vault} className="grid gap-2">
          <h3 className="text-xs font-medium text-muted-foreground">{vault}</h3>
          <ul className="grid gap-1">
            {devices.map((device) => (
              <li key={device.id} className="flex items-center gap-2 text-sm">
                <MonitorSmartphoneIcon className="size-4 text-success" />
                <span>{device.name}</span>
                <span className="ml-auto text-muted-foreground">
                  {device.last_seen_at !== null && device.last_seen_at !== undefined
                    ? formatRelative(device.last_seen_at)
                    : ""}
                </span>
              </li>
            ))}
          </ul>
        </div>
      ))}
    </div>
  );
}

function Activity() {
  const { t } = useTranslation();
  const audit = useQuery(recentAuditQuery);
  if (audit.isPending) return <Skeleton className="h-24" />;
  if (audit.isError) return <ErrorAlert error={audit.error} />;
  if (audit.data.items.length === 0) {
    return <p className="text-sm text-muted-foreground">{t("overview.noActivity")}</p>;
  }
  return (
    <ol className="grid gap-2">
      {audit.data.items.map((row) => (
        <li key={row.id} className="flex items-baseline gap-2 text-sm">
          <span>{auditSentence(row)}</span>
          <span className="ml-auto shrink-0 text-xs text-muted-foreground">
            {actorLabel(row.actor_kind)} · {formatRelative(row.ts)}
          </span>
        </li>
      ))}
    </ol>
  );
}

type Step = {
  key: string;
  title: string;
  body: string;
  done: boolean;
  problem?: boolean;
  /** Needs attention but nothing is broken (the backup reminder). */
  warning?: boolean;
  /** A command for the deployer to run on the host. */
  command?: string;
};

type Translate = (key: string, options?: Record<string, unknown>) => string;

/** What docs/08 §7.1 suggests running; shown with the backup reminder. */
const BACKUP_COMMAND = "./backup.sh ~/obsync-backups";

/** docs/06-admin-console.md §3.1: hidden once every step is done. */
export function checklistSteps(
  overview: Overview,
  system: System | undefined,
  t: Translate,
): Step[] {
  const couch = system?.couchdb;
  const couchOk =
    !!couch?.reachable &&
    couch.version_supported !== false &&
    (couch.node_config ?? []).every((check) => check.ok);
  const sync = (system?.config as { sync?: { public_url?: string } } | undefined)?.sync;
  const httpsSync = sync?.public_url?.startsWith("https://") ?? true;
  const systemOk = couchOk && httpsSync;
  const steps: Step[] = [
    {
      key: "system",
      title: t("checklist.system"),
      body: !couchOk
        ? t("checklist.systemProblem")
        : !httpsSync
          ? t("checklist.syncHttp")
          : t("checklist.systemOk"),
      done: systemOk,
      problem: system !== undefined && !systemOk,
    },
    {
      key: "vault",
      title: t("checklist.vault"),
      body: t("checklist.vaultBody"),
      done: overview.vaults.total > 0,
    },
    {
      key: "device",
      title: t("checklist.device"),
      body: t("checklist.deviceBody"),
      done: overview.devices.total > 0,
    },
    {
      key: "sync",
      title: t("checklist.sync"),
      body: t("checklist.syncBody"),
      done: overview.devices.total - overview.devices.never_seen > 0,
    },
  ];
  // docs/06-admin-console.md §3.1: only while the reminder is due.
  if (overview.backup.due) {
    const last = overview.backup.last_at;
    steps.push({
      key: "backup",
      title: t("checklist.backup"),
      body:
        last == null
          ? t("checklist.backupNever")
          : t("checklist.backupOverdue", { ago: formatRelative(last) }),
      done: false,
      warning: true,
      command: BACKUP_COMMAND,
    });
  }
  return steps;
}

function Checklist({ overview }: { overview: Overview }) {
  const { t } = useTranslation();
  const system = useQuery(systemQuery).data;
  const steps = checklistSteps(overview, system, t as unknown as Translate);
  const dismiss = useAction({
    run: () => call(api.POST("/api/backup/reminder/dismiss")),
    invalidates: [["overview"], ["system"]],
    onSuccess: (status) => {
      toast.success(t("checklist.backupDismissed", { count: status.reminder_days }));
    },
  });
  const done = steps.filter((step) => step.done).length;
  if (system && done === steps.length) return null;
  return (
    <Card>
      <CardHeader className="flex flex-row items-baseline justify-between">
        <CardTitle>{t("checklist.title")}</CardTitle>
        <span className="text-sm text-muted-foreground">
          {t("checklist.progress", { done, total: steps.length })}
        </span>
      </CardHeader>
      <CardContent>
        <ol className="grid gap-3">
          {steps.map((step) => {
            const Icon = step.done
              ? CircleCheckIcon
              : step.problem || step.warning
                ? CircleAlertIcon
                : CircleDashedIcon;
            return (
              <li key={step.key} className="flex gap-3">
                <Icon
                  className={cn(
                    "mt-0.5 size-5 shrink-0",
                    step.done
                      ? "text-success"
                      : step.problem
                        ? "text-destructive"
                        : step.warning
                          ? "text-warning"
                          : "text-muted-foreground",
                  )}
                />
                <div className="grid gap-0.5">
                  <span className={cn("font-medium", step.done && "text-muted-foreground")}>
                    {step.title}
                  </span>
                  <span className="text-sm text-muted-foreground">{step.body}</span>
                  {step.command && (
                    <code className="mt-1 w-fit rounded-md bg-muted px-2 py-1 font-mono text-xs">
                      {step.command}
                    </code>
                  )}
                </div>
                {step.key === "backup" && (
                  <Button
                    variant="outline"
                    size="sm"
                    className="ml-auto self-center"
                    disabled={dismiss.isPending}
                    onClick={() => dismiss.mutate(undefined)}
                  >
                    {t("checklist.backupDismiss")}
                  </Button>
                )}
                {step.key === "device" && !step.done && overview.vaults.total > 0 && (
                  <Button asChild size="sm" className="ml-auto self-center">
                    <Link to="/devices/new">{t("devices.add")}</Link>
                  </Button>
                )}
                {step.key === "vault" && !step.done && (
                  <CreateVaultDialog
                    trigger={
                      <Button size="sm" className="ml-auto self-center">
                        {t("vaults.create")}
                      </Button>
                    }
                  />
                )}
              </li>
            );
          })}
        </ol>
      </CardContent>
    </Card>
  );
}

export function OverviewPage() {
  const { t } = useTranslation();
  const overview = useQuery(overviewQuery);
  return (
    <div className="grid gap-6">
      <PageHeader title={t("overview.title")} />
      {overview.isPending ? (
        <Skeleton className="h-48" />
      ) : overview.isError ? (
        <ErrorAlert error={overview.error} />
      ) : (
        <>
          <Checklist overview={overview.data} />
          <div className="grid gap-6 md:grid-cols-2">
            <Section title={t("overview.health")}>
              <Health overview={overview.data} />
            </Section>
            <Section title={t("overview.stats")}>
              <Totals overview={overview.data} />
            </Section>
            <Section title={t("overview.alerts")} className="md:col-span-2">
              <Alerts />
            </Section>
            <Section title={t("overview.online")}>
              <OnlineDevices overview={overview.data} />
            </Section>
            <Section title={t("overview.activity")}>
              <Activity />
            </Section>
          </div>
        </>
      )}
    </div>
  );
}
