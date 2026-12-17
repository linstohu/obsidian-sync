import { useQuery } from "@tanstack/react-query";
import { CircleAlertIcon, CircleCheckIcon, RefreshCwIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { api, call } from "@/api/client";
import { systemQuery } from "@/api/queries";
import { Credits } from "@/components/credits";
import { ErrorAlert } from "@/components/error-alert";
import { PageHeader } from "@/components/page-header";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { notReadyReason } from "@/lib/describe";
import { formatDateTime, formatRelative } from "@/lib/format";
import { useAction } from "@/lib/use-action";

/** `{a: {b: 1}}` → `[["a.b", "1"]]`, for showing the configuration. */
export function flattenConfig(value: unknown, prefix = ""): [string, string][] {
  if (value !== null && typeof value === "object" && !Array.isArray(value)) {
    return Object.entries(value).flatMap(([key, inner]) =>
      flattenConfig(inner, prefix ? `${prefix}.${key}` : key),
    );
  }
  if (Array.isArray(value)) return [[prefix, value.join(", ")]];
  return [[prefix, value === null || value === undefined ? "" : String(value)]];
}

export function SystemPage() {
  const { t } = useTranslation();
  const system = useQuery({ ...systemQuery, staleTime: 0 });
  const check = useAction({
    run: () => call(api.POST("/api/system/check")),
    invalidates: [["system"], ["overview"]],
    onSuccess: () => {
      toast.success(t("system.checkStarted"));
    },
  });
  const action = (
    <Button variant="outline" disabled={check.isPending} onClick={() => check.mutate(undefined)}>
      <RefreshCwIcon className={check.isPending ? "animate-spin" : undefined} />
      {t("system.checkNow")}
    </Button>
  );
  if (system.isPending) return <Skeleton className="h-64" />;
  if (system.isError) return <ErrorAlert error={system.error} />;
  const { couchdb, backup } = system.data;
  return (
    <div className="grid gap-6">
      <PageHeader
        title={t("system.title")}
        description={t("system.description")}
        actions={action}
      />
      <Card>
        <CardContent>
          <dl className="grid gap-4 sm:grid-cols-2">
            <div>
              <dt className="text-xs text-muted-foreground">{t("system.version")}</dt>
              <dd className="font-mono">{system.data.version}</dd>
            </div>
            <div>
              <dt className="text-xs text-muted-foreground">{t("system.couchdb")}</dt>
              <dd className="flex flex-wrap items-center gap-2">
                {couchdb.reachable ? (
                  <Badge variant="secondary">
                    <CircleCheckIcon className="text-success" />
                    {t("system.reachable")}
                  </Badge>
                ) : (
                  <Badge variant="destructive">
                    <CircleAlertIcon />
                    {t("system.unreachable")}
                  </Badge>
                )}
                {couchdb.version && (
                  <span className="font-mono text-sm">
                    {t("system.couchVersion", { version: couchdb.version })}
                  </span>
                )}
              </dd>
            </div>
            {backup && (
              <div>
                <dt className="text-xs text-muted-foreground">{t("system.lastBackup")}</dt>
                <dd className="flex flex-wrap items-center gap-2">
                  <span>
                    {backup.last_at == null
                      ? t("system.neverBackedUp")
                      : `${formatDateTime(backup.last_at)} · ${formatRelative(backup.last_at)}`}
                  </span>
                  {backup.due && (
                    <Badge variant="warning">
                      <CircleAlertIcon />
                      {t("system.backupDue")}
                    </Badge>
                  )}
                </dd>
                <dd className="text-xs text-muted-foreground">
                  {backup.reminder_days > 0
                    ? t("system.backupReminder", { count: backup.reminder_days })
                    : t("system.backupReminderOff")}
                </dd>
              </div>
            )}
          </dl>
          {couchdb.version_supported === false && (
            <Alert variant="destructive" className="mt-4">
              <CircleAlertIcon />
              <AlertDescription>
                {t("system.unsupported", {
                  version: couchdb.version ?? "?",
                  minimum: couchdb.minimum_version,
                })}
              </AlertDescription>
            </Alert>
          )}
        </CardContent>
      </Card>
      {system.data.not_ready && (
        <Alert variant="destructive">
          <CircleAlertIcon />
          <AlertTitle>{t("notReady.title")}</AlertTitle>
          <AlertDescription>
            <p className="font-medium">{notReadyReason(system.data.not_ready.code)}</p>
            <p>{t("notReady.body")}</p>
            <dl className="mt-2 grid gap-1 text-xs">
              <dt className="text-muted-foreground">{t("notReady.details")}</dt>
              <dd className="font-mono break-all">{system.data.not_ready.message}</dd>
              {system.data.not_ready.hint && (
                <>
                  <dt className="text-muted-foreground">{t("notReady.hint")}</dt>
                  <dd className="font-mono break-all">{system.data.not_ready.hint}</dd>
                </>
              )}
            </dl>
          </AlertDescription>
        </Alert>
      )}
      {couchdb.node_config && (
        <Card>
          <CardHeader>
            <CardTitle>{t("system.nodeConfig")}</CardTitle>
          </CardHeader>
          <CardContent>
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{t("system.setting")}</TableHead>
                  <TableHead>{t("system.expected")}</TableHead>
                  <TableHead>{t("system.actual")}</TableHead>
                  <TableHead className="w-0">
                    <span className="sr-only">{t("system.status")}</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {couchdb.node_config.map((row) => (
                  <TableRow key={`${row.section}/${row.key}`}>
                    <TableCell className="font-mono text-xs">
                      [{row.section}] {row.key}
                    </TableCell>
                    <TableCell label={t("system.expected")} className="font-mono text-xs">
                      {row.expected}
                    </TableCell>
                    <TableCell label={t("system.actual")} className="font-mono text-xs">
                      {row.actual ?? "—"}
                    </TableCell>
                    <TableCell>
                      {row.ok ? (
                        <CircleCheckIcon
                          className="size-4 text-success"
                          aria-label={t("common.ok")}
                        />
                      ) : (
                        <CircleAlertIcon
                          className="size-4 text-destructive"
                          aria-label={t("common.mismatch")}
                        />
                      )}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </CardContent>
        </Card>
      )}
      <Card>
        <CardHeader>
          <CardTitle>{t("system.config")}</CardTitle>
          <CardDescription>{t("system.configBody")}</CardDescription>
        </CardHeader>
        <CardContent>
          <dl className="grid gap-x-6 gap-y-2 font-mono text-xs sm:grid-cols-[auto_1fr]">
            {flattenConfig(system.data.config).map(([key, value]) => (
              <div key={key} className="contents">
                <dt className="text-muted-foreground">{key}</dt>
                <dd className="break-all">{value === "" ? t("system.none") : value}</dd>
              </div>
            ))}
          </dl>
        </CardContent>
      </Card>
      <Credits className="py-2" />
    </div>
  );
}
