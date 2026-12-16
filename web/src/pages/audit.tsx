import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { ChevronRightIcon, XIcon } from "lucide-react";
import { Fragment, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import type { Schemas } from "@/api/client";
import { adminsQuery, auditListQuery, systemQuery } from "@/api/queries";
import { ErrorAlert } from "@/components/error-alert";
import { EmptyState, LoadMore } from "@/components/list-parts";
import { PageHeader } from "@/components/page-header";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { actorLabel, auditSentence } from "@/lib/describe";
import { formatDay, formatTime } from "@/lib/format";

export const CATEGORIES = [
  "auth",
  "user",
  "vault",
  "device",
  "admin",
  "sync",
  "lockout",
  "alert",
  "storage_account",
] as const;
const ACTORS = ["admin", "device", "system", "cli", "anonymous"] as const;
const PERIODS = { "1d": 86_400_000, "7d": 7 * 86_400_000, "30d": 30 * 86_400_000 } as const;
type Period = keyof typeof PERIODS | "all";
const TARGETS = ["user", "vault", "device", "admin"] as const;

export type AuditSearch = {
  category?: (typeof CATEGORIES)[number];
  actor?: (typeof ACTORS)[number];
  period?: Period;
  target_kind?: (typeof TARGETS)[number];
  target_id?: string;
};

const oneOf = <T extends string>(values: readonly T[], value: unknown): T | undefined =>
  values.includes(value as T) ? (value as T) : undefined;

export function validateAuditSearch(search: Record<string, unknown>): AuditSearch {
  const out: AuditSearch = {};
  const category = oneOf(CATEGORIES, search.category);
  if (category) out.category = category;
  const actor = oneOf(ACTORS, search.actor);
  if (actor) out.actor = actor;
  const period = oneOf(["1d", "7d", "30d", "all"] as const, search.period);
  if (period) out.period = period;
  const targetKind = oneOf(TARGETS, search.target_kind);
  if (targetKind && typeof search.target_id === "string") {
    out.target_kind = targetKind;
    out.target_id = search.target_id;
  }
  return out;
}

/** Entries are newest first; a heading starts each day. */
export function groupByDay<T extends { ts: number }>(rows: T[]): { day: string; rows: T[] }[] {
  const groups: { day: string; rows: T[] }[] = [];
  for (const row of rows) {
    const day = formatDay(row.ts);
    const last = groups.at(-1);
    if (last?.day === day) last.rows.push(row);
    else groups.push({ day, rows: [row] });
  }
  return groups;
}

function TargetLink({ row }: { row: Schemas["AuditRow"] }): ReactNode {
  const { t } = useTranslation();
  const id = row.target_id;
  if (!id) return null;
  const link =
    row.target_kind === "vault" ? (
      <Link to="/vaults/$vaultId" params={{ vaultId: id }} className="hover:underline">
        {t("nav.vaults")}
      </Link>
    ) : row.target_kind === "device" ? (
      <Link to="/devices/$deviceId" params={{ deviceId: id }} className="hover:underline">
        {t("nav.devices")}
      </Link>
    ) : row.target_kind === "user" ? (
      <Link to="/users/$userId" params={{ userId: id }} className="hover:underline">
        {t("nav.users")}
      </Link>
    ) : null;
  const kind = oneOf(TARGETS, row.target_kind);
  return (
    <>
      {link}
      {kind && (
        <Link to="/audit" search={{ target_kind: kind, target_id: id }} className="hover:underline">
          {t("audit.target")}
        </Link>
      )}
    </>
  );
}

function prettyDetail(detail: string): string {
  try {
    return JSON.stringify(JSON.parse(detail), null, 2);
  } catch {
    return detail;
  }
}

function Entry({ row, admins }: { row: Schemas["AuditRow"]; admins: Map<string, string> }) {
  const { t } = useTranslation();
  const who =
    row.actor_kind === "admin" && row.actor_id && admins.has(row.actor_id)
      ? admins.get(row.actor_id)
      : actorLabel(row.actor_kind);
  const failed = /failed|forbidden|refused|lockout_set/.test(row.action.replaceAll(".", "_"));
  return (
    <li className="grid grid-cols-[5.5rem_1fr] gap-x-3 py-2">
      <time className="pt-0.5 font-mono text-xs text-muted-foreground tabular-nums">
        {formatTime(row.ts)}
      </time>
      <Collapsible>
        <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <CollapsibleTrigger className="group flex items-center gap-1 text-left text-sm font-medium">
            <ChevronRightIcon className="size-3.5 text-muted-foreground transition-transform group-data-[state=open]:rotate-90" />
            {auditSentence(row)}
          </CollapsibleTrigger>
          {failed && <Badge variant="destructive">{row.action}</Badge>}
          <span className="text-xs text-muted-foreground">
            {who}
            {row.ip ? ` · ${row.ip}` : ""}
          </span>
        </div>
        <CollapsibleContent className="mt-2 ml-5 grid gap-2 text-xs">
          <div className="flex flex-wrap gap-x-4 gap-y-1 text-muted-foreground">
            <code className="font-mono">{row.action}</code>
            {row.request_id && (
              <span>
                {t("audit.request")}: <code className="font-mono">{row.request_id}</code>
              </span>
            )}
            <TargetLink row={row} />
          </div>
          {row.detail && (
            <pre className="max-w-full overflow-x-auto rounded-md bg-muted p-2 font-mono">
              {prettyDetail(row.detail)}
            </pre>
          )}
        </CollapsibleContent>
      </Collapsible>
    </li>
  );
}

export function AuditPage({ search }: { search: AuditSearch }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const system = useQuery(systemQuery);
  const admins = useQuery(adminsQuery);
  const adminNames = new Map((admins.data?.items ?? []).map((admin) => [admin.id, admin.username]));
  const period: Period = search.period ?? "7d";
  const audit = useInfiniteQuery(
    auditListQuery({
      category: search.category ? `${search.category}.` : undefined,
      actor: search.actor,
      span: period === "all" ? undefined : PERIODS[period],
      targetKind: search.target_kind,
      targetId: search.target_id,
    }),
  );
  const rows = audit.data?.pages.flatMap((page) => page.items) ?? [];
  const retention = (system.data?.config as { storage?: { audit_retention_days?: number } })
    ?.storage?.audit_retention_days;
  const set = (patch: Partial<AuditSearch>) => {
    const next: Record<string, unknown> = { ...search, ...patch };
    for (const key of Object.keys(next)) if (next[key] === undefined) delete next[key];
    return navigate({ to: "/audit", search: next as AuditSearch });
  };
  return (
    <div className="grid gap-6">
      <PageHeader
        title={t("audit.title")}
        description={retention ? t("audit.description", { days: retention }) : undefined}
      />
      <div className="flex flex-wrap items-center gap-2">
        <Select
          value={search.category ?? "all"}
          onValueChange={(value) =>
            set({ category: value === "all" ? undefined : oneOf(CATEGORIES, value) })
          }
        >
          <SelectTrigger className="w-48" aria-label={t("audit.category")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="all">{t("audit.allCategories")}</SelectItem>
            {CATEGORIES.map((category) => (
              <SelectItem key={category} value={category}>
                {t(`audit.categories.${category}`)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Select
          value={search.actor ?? "all"}
          onValueChange={(value) =>
            set({ actor: value === "all" ? undefined : oneOf(ACTORS, value) })
          }
        >
          <SelectTrigger className="w-40" aria-label={t("audit.actor")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="all">{t("audit.anyActor")}</SelectItem>
            {ACTORS.map((actor) => (
              <SelectItem key={actor} value={actor}>
                {actorLabel(actor)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Select
          value={period}
          onValueChange={(value) => set({ period: value === "7d" ? undefined : (value as Period) })}
        >
          <SelectTrigger className="w-40" aria-label={t("audit.period")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            {(["1d", "7d", "30d", "all"] as const).map((value) => (
              <SelectItem key={value} value={value}>
                {t(`audit.periods.${value}`)}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {search.target_id && (
          <Button
            variant="secondary"
            size="sm"
            onClick={() => set({ target_kind: undefined, target_id: undefined })}
          >
            <XIcon />
            {t("audit.clearTarget")}
          </Button>
        )}
      </div>
      {audit.isPending ? (
        <Skeleton className="h-64" />
      ) : audit.isError ? (
        <ErrorAlert error={audit.error} />
      ) : rows.length === 0 ? (
        <EmptyState message={t("audit.empty")} />
      ) : (
        <div className="grid gap-6">
          {groupByDay(rows).map((group) => (
            <Fragment key={group.day}>
              <section aria-label={group.day}>
                <h2 className="sticky top-0 z-10 border-b bg-background py-1 text-sm font-medium text-muted-foreground">
                  {group.day}
                </h2>
                <ol className="divide-y">
                  {group.rows.map((row) => (
                    <Entry key={row.id} row={row} admins={adminNames} />
                  ))}
                </ol>
              </section>
            </Fragment>
          ))}
          <LoadMore {...audit} />
        </div>
      )}
    </div>
  );
}
