import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { alertsListQuery, lockoutsQuery, signInsQuery } from "@/api/queries";
import { AlertItem } from "@/components/alert-item";
import { ErrorAlert } from "@/components/error-alert";
import { LoadMore } from "@/components/list-parts";
import { LiftLockout, LockoutStatus } from "@/components/lockout";
import { PageHeader } from "@/components/page-header";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { auditSentence } from "@/lib/describe";
import { formatRelative } from "@/lib/format";
import { activeLockouts, lockoutSubject } from "@/lib/security";
import { useNow } from "@/lib/use-now";

function Lockouts() {
  const { t } = useTranslation();
  const query = useQuery(lockoutsQuery);
  const now = useNow();
  if (query.isPending) return <Skeleton className="h-16" />;
  if (query.isError) return <ErrorAlert error={query.error} />;
  const lockouts = activeLockouts(query.data, now);
  if (lockouts.length === 0) {
    return <p className="text-sm text-muted-foreground">{t("security.noLockouts")}</p>;
  }
  return (
    <ul className="grid gap-3">
      {lockouts.map((lockout) => {
        const subject = lockoutSubject(lockout.key);
        return (
          <li key={lockout.key} className="flex flex-wrap items-center gap-x-3 gap-y-1">
            <span className="font-medium">
              {subject.kind === "sync_login" ? (
                <code className="font-mono text-sm">{subject.login}</code>
              ) : subject.kind === "other" ? (
                <code className="font-mono text-sm">{subject.key}</code>
              ) : (
                <span className="font-mono text-sm">{subject.ip}</span>
              )}
            </span>
            <LockoutStatus lockout={lockout} now={now} />
            <div className="ml-auto">
              <LiftLockout lockout={lockout} />
            </div>
          </li>
        );
      })}
    </ul>
  );
}

function Alerts() {
  const { t } = useTranslation();
  const [view, setView] = useState<"attention" | "all">("attention");
  const query = useInfiniteQuery(alertsListQuery(view));
  const rows = query.data?.pages.flatMap((page) => page.items) ?? [];
  return (
    <div className="grid gap-4">
      <div className="flex gap-2" role="radiogroup" aria-label={t("security.alerts")}>
        {(["attention", "all"] as const).map((value) => (
          <Button
            key={value}
            size="sm"
            role="radio"
            aria-checked={view === value}
            variant={view === value ? "default" : "outline"}
            onClick={() => setView(value)}
          >
            {value === "attention" ? t("security.needsAttention") : t("security.allAlerts")}
          </Button>
        ))}
      </div>
      {query.isPending ? (
        <Skeleton className="h-16" />
      ) : query.isError ? (
        <ErrorAlert error={query.error} />
      ) : rows.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("overview.noAlerts")}</p>
      ) : (
        <ul className="grid gap-3">
          {rows.map((alert) => (
            <AlertItem key={alert.id} alert={alert} />
          ))}
        </ul>
      )}
      <LoadMore
        hasNextPage={query.hasNextPage}
        isFetchingNextPage={query.isFetchingNextPage}
        fetchNextPage={query.fetchNextPage}
      />
    </div>
  );
}

function SignIns() {
  const { t } = useTranslation();
  const query = useQuery(signInsQuery);
  if (query.isPending) return <Skeleton className="h-16" />;
  if (query.isError) return <ErrorAlert error={query.error} />;
  return (
    <div className="grid gap-3">
      <ul className="grid gap-2">
        {query.data.items.map((row) => (
          <li key={row.id} className="flex flex-wrap items-baseline gap-x-3 text-sm">
            <span
              className={
                row.action === "auth.admin.login_failed" ? "font-medium text-destructive" : ""
              }
            >
              {auditSentence(row)}
            </span>
            {row.ip && <span className="font-mono text-xs text-muted-foreground">{row.ip}</span>}
            <span className="ml-auto text-muted-foreground">{formatRelative(row.ts)}</span>
          </li>
        ))}
      </ul>
      <Link
        to="/audit"
        search={{ category: "auth" }}
        className="justify-self-start text-sm font-medium underline underline-offset-4"
      >
        {t("security.allSignIns")}
      </Link>
    </div>
  );
}

export function SecurityPage() {
  const { t } = useTranslation();
  return (
    <div className="grid gap-6">
      <PageHeader title={t("security.title")} description={t("security.description")} />
      <Card>
        <CardHeader>
          <CardTitle>{t("security.lockouts")}</CardTitle>
          <CardDescription>{t("security.lockoutsBody")}</CardDescription>
        </CardHeader>
        <CardContent>
          <Lockouts />
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>{t("security.alerts")}</CardTitle>
        </CardHeader>
        <CardContent>
          <Alerts />
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>{t("security.signIns")}</CardTitle>
        </CardHeader>
        <CardContent>
          <SignIns />
        </CardContent>
      </Card>
    </div>
  );
}
