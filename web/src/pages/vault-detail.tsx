import { zodResolver } from "@hookform/resolvers/zod";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import {
  ChevronDownIcon,
  CircleAlertIcon,
  MonitorSmartphoneIcon,
  PencilIcon,
  PlusIcon,
  RefreshCwIcon,
} from "lucide-react";
import { type ReactNode, useState } from "react";
import { useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { z } from "zod";
import { ApiError, api, call, type Schemas } from "@/api/client";
import {
  devicesListQuery,
  lastCompactionQuery,
  storageAccountsQuery,
  vaultQuery,
} from "@/api/queries";
import { DangerDialog } from "@/components/danger-dialog";
import { ErrorAlert } from "@/components/error-alert";
import { HistoryLink } from "@/components/history-link";
import { EmptyState, LoadMore } from "@/components/list-parts";
import { PageHeader } from "@/components/page-header";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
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
import { VaultState } from "@/components/vault-state";
import { compactionSizes } from "@/lib/describe";
import { formatBytes, formatDateTime, formatRelative } from "@/lib/format";
import { displayText } from "@/lib/rules";
import { useAction } from "@/lib/use-action";
import { DeviceTable } from "./devices";
import { useUsersBrief } from "./vaults";

type Vault = Schemas["VaultView"];

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="grid gap-0.5">
      <dt className="text-xs text-muted-foreground">{label}</dt>
      <dd className="text-sm">{children}</dd>
    </div>
  );
}

function RenameDialog({ vault }: { vault: Vault }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const form = useForm<{ name: string }>({
    resolver: zodResolver(z.object({ name: displayText })),
    values: { name: vault.name },
  });
  const rename = useAction({
    run: (name: string) =>
      call(api.PATCH("/api/vaults/{id}", { params: { path: { id: vault.id } }, body: { name } })),
    invalidates: [["vaults"]],
    quiet: true,
    onSuccess: () => {
      toast.success(t("vaults.renamed"));
      setOpen(false);
    },
  });
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button variant="outline">
          <PencilIcon />
          {t("vaults.rename")}
        </Button>
      </DialogTrigger>
      <DialogContent>
        <form
          noValidate
          className="grid gap-4"
          onSubmit={form.handleSubmit((values) => rename.mutate(values.name))}
        >
          <DialogHeader>
            <DialogTitle>{t("vaults.rename")}</DialogTitle>
          </DialogHeader>
          <FieldGroup>
            <Field data-invalid={!!form.formState.errors.name}>
              <FieldLabel htmlFor="rename-vault">{t("vaults.name")}</FieldLabel>
              <Input id="rename-vault" autoComplete="off" {...form.register("name")} />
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

function Devices({ vault }: { vault: Vault }) {
  const { t } = useTranslation();
  const users = useUsersBrief();
  const devices = useInfiniteQuery(devicesListQuery({ vaultId: vault.id }));
  const rows = devices.data?.pages.flatMap((page) => page.items) ?? [];
  const add = (
    <Button asChild variant="outline" size="sm" disabled={vault.state !== "ready"}>
      <Link to="/devices/new" search={{ vault: vault.id }}>
        <PlusIcon />
        {t("devices.add")}
      </Link>
    </Button>
  );
  return (
    <Card>
      <CardHeader className="flex flex-row items-center justify-between">
        <CardTitle>{t("vaults.devices")}</CardTitle>
        {vault.state === "ready" && rows.length > 0 && add}
      </CardHeader>
      <CardContent>
        {devices.isPending ? (
          <Skeleton className="h-16" />
        ) : devices.isError ? (
          <ErrorAlert error={devices.error} />
        ) : rows.length === 0 ? (
          <EmptyState
            message={t("vaults.noDevices")}
            action={vault.state === "ready" ? add : undefined}
          />
        ) : (
          <>
            <DeviceTable devices={rows} showVault={false} showOwner={!users.single} />
            <LoadMore {...devices} />
          </>
        )}
      </CardContent>
    </Card>
  );
}

function Maintenance({ vault }: { vault: Vault }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const size = formatBytes(vault.stats?.file_size);
  const setState = useAction({
    run: (state: "ready" | "disabled") =>
      call(api.PATCH("/api/vaults/{id}", { params: { path: { id: vault.id } }, body: { state } })),
    invalidates: [["vaults"], ["overview"]],
    onSuccess: (_, state) => {
      if (state === "disabled") {
        toast.success(t("vaults.disabledToast"), {
          action: { label: t("vaults.undo"), onClick: () => setState.mutate("ready") },
        });
      } else {
        toast.success(t("vaults.enabledToast"));
      }
    },
  });
  const reset = useAction({
    run: () => call(api.POST("/api/vaults/{id}/reset", { params: { path: { id: vault.id } } })),
    invalidates: [["vaults"]],
    onSuccess: () => {
      toast.success(t("vaults.resetStarted"));
    },
  });
  // When a compaction starts here, poll its audit entry until a newer one
  // than `seen` appears (the server records it once CouchDB is done).
  const [awaiting, setAwaiting] = useState<{ seen?: string; at: number } | null>(null);
  const lastCompaction = useQuery({
    ...lastCompactionQuery(vault.id),
    refetchInterval: (query) =>
      awaiting &&
      query.state.data?.items[0]?.id === awaiting.seen &&
      Date.now() - awaiting.at < 30 * 60_000
        ? 3_000
        : false,
  }).data?.items[0];
  const compact = useAction({
    run: () => call(api.POST("/api/vaults/{id}/compact", { params: { path: { id: vault.id } } })),
    invalidates: [["vaults"]],
    onSuccess: () => {
      setAwaiting({ seen: lastCompaction?.id, at: Date.now() });
      toast.success(t("vaults.compactStarted"));
    },
  });
  const compacting = compact.isPending || vault.stats?.compact_running === true;
  const compactedSizes = compactionSizes(lastCompaction?.detail);
  const remove = useAction({
    run: () =>
      call(
        api.DELETE("/api/vaults/{id}", {
          params: { path: { id: vault.id } },
          body: { confirm_name: vault.name },
        }),
      ),
    invalidates: [["vaults"], ["users"], ["overview"]],
    onSuccess: async () => {
      toast.success(t("vaults.deleteStarted"));
      await navigate({ to: "/vaults", search: {} });
    },
  });
  const busy = vault.state !== "ready" && vault.state !== "disabled";
  return (
    <Card>
      <CardHeader>
        <CardTitle>{t("vaults.maintenance")}</CardTitle>
      </CardHeader>
      <CardContent className="grid gap-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="max-w-prose text-sm text-muted-foreground">{t("vaults.disableBody")}</p>
          {vault.state === "disabled" ? (
            <Button
              variant="outline"
              disabled={setState.isPending}
              onClick={() => setState.mutate("ready")}
            >
              {t("vaults.enable")}
            </Button>
          ) : (
            <Button
              variant="outline"
              disabled={setState.isPending || vault.state !== "ready"}
              onClick={() => setState.mutate("disabled")}
            >
              {t("vaults.disable")}
            </Button>
          )}
        </div>
        <Separator />
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="grid max-w-prose gap-1 text-sm text-muted-foreground">
            <p>{t("vaults.compactBody")}</p>
            {lastCompaction && compactedSizes && (
              <p>
                {t("vaults.lastCompaction", {
                  when: formatRelative(lastCompaction.ts),
                  before: formatBytes(compactedSizes.before),
                  after: formatBytes(compactedSizes.after),
                })}
              </p>
            )}
          </div>
          <Button
            variant="outline"
            disabled={busy || compacting || !vault.stats}
            onClick={() => compact.mutate(undefined)}
          >
            {compacting ? t("vaults.compacting") : t("vaults.compact")}
          </Button>
        </div>
        <Separator />
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="grid max-w-prose gap-1 text-sm text-muted-foreground">
            <p>{t("vaults.resetBody")}</p>
            <p>{t("vaults.resetSteps")}</p>
          </div>
          <DangerDialog
            trigger={
              <Button variant="destructive" disabled={busy}>
                {t("vaults.reset")}
              </Button>
            }
            title={t("vaults.reset")}
            description={t("vaults.resetBody")}
            details={<p className="text-sm text-muted-foreground">{t("vaults.resetSteps")}</p>}
            confirmName={vault.name}
            action={t("vaults.reset")}
            busy={reset.isPending}
            onConfirm={() => reset.mutateAsync(undefined)}
          />
        </div>
        <Separator />
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="max-w-prose text-sm text-muted-foreground">
            {t("vaults.deleteBody", { count: vault.devices, size })}
          </p>
          <DangerDialog
            trigger={
              <Button variant="destructive" disabled={vault.state === "deleting"}>
                {t("vaults.delete")}
              </Button>
            }
            title={t("vaults.delete")}
            description={t("vaults.deleteBody", { count: vault.devices, size })}
            confirmName={vault.name}
            action={t("vaults.delete")}
            busy={remove.isPending}
            onConfirm={() => remove.mutateAsync(undefined)}
          />
        </div>
      </CardContent>
    </Card>
  );
}

function StorageAccounts({ vault }: { vault: Vault }) {
  const { t } = useTranslation();
  const query = useQuery(storageAccountsQuery(vault.id));
  const rotate = useAction({
    run: (accountId: string) =>
      call(
        api.POST("/api/vaults/{id}/storage-accounts/{account_id}/rotate", {
          params: { path: { id: vault.id, account_id: accountId } },
        }),
      ),
    invalidates: [["vaults", "accounts", vault.id]],
    onSuccess: () => {
      toast.success(t("vaults.rotateStarted"));
    },
  });
  const settled = vault.state === "ready" || vault.state === "disabled";
  const underway = query.data?.some((account) => account.state !== "active") ?? true;
  return (
    <div className="grid gap-2">
      <h3 className="text-sm font-medium">{t("vaults.accounts")}</h3>
      <p className="max-w-prose text-sm text-muted-foreground">{t("vaults.accountsBody")}</p>
      {query.isError && <ErrorAlert error={query.error} />}
      {query.isPending && <Skeleton className="h-10" />}
      <ul className="grid gap-2">
        {query.data?.map((account) => (
          <li
            key={account.id}
            className="flex flex-wrap items-center justify-between gap-2 rounded-md border p-3"
          >
            <div className="grid gap-1">
              <code className="font-mono text-xs">{account.username}</code>
              <div className="flex flex-wrap items-center gap-2 text-sm text-muted-foreground">
                <Badge variant={account.state === "active" ? "secondary" : "outline"}>
                  {account.state === "retiring"
                    ? t("vaults.accountState_retiring", {
                        time: account.retire_after ? formatDateTime(account.retire_after) : "",
                      })
                    : account.state === "pending"
                      ? t("vaults.accountState_pending")
                      : t("vaults.accountState_active")}
                </Badge>
                <span>{t("vaults.accountDevices", { count: account.devices })}</span>
              </div>
            </div>
            {account.state === "active" && (
              <Button
                variant="outline"
                size="sm"
                disabled={!settled || underway || rotate.isPending}
                onClick={() => rotate.mutate(account.id)}
              >
                <RefreshCwIcon />
                {t("vaults.rotate")}
              </Button>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

export function VaultDetailPage({ vaultId }: { vaultId: string }) {
  const { t } = useTranslation();
  const users = useUsersBrief();
  const query = useQuery(vaultQuery(vaultId));
  const retry = useAction({
    run: () => call(api.POST("/api/vaults/{id}/reconcile", { params: { path: { id: vaultId } } })),
    invalidates: [["vaults"]],
    onSuccess: () => {
      toast.success(t("vaults.retried"));
    },
  });

  const back = (
    <Link to="/vaults" search={{}} className="text-sm text-muted-foreground hover:underline">
      ← {t("vaults.back")}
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
  const vault = query.data;
  return (
    <div className="grid gap-6">
      {back}
      <PageHeader
        title={vault.name}
        description={users.single ? undefined : vault.user_name}
        actions={
          <>
            <HistoryLink kind="vault" id={vault.id} />
            <RenameDialog vault={vault} />
          </>
        }
      />
      <div className="-mt-4">
        <VaultState vault={vault} />
      </div>
      {vault.last_error && (
        <Alert variant="destructive">
          <CircleAlertIcon />
          <AlertTitle>{t("vaultState.failing")}</AlertTitle>
          <AlertDescription className="flex flex-wrap items-center gap-3">
            {t("vaults.failingHint")}
            <Button
              size="sm"
              variant="outline"
              disabled={retry.isPending}
              onClick={() => retry.mutate(undefined)}
            >
              <RefreshCwIcon />
              {t("vaults.retry")}
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {vault.state === "ready" && vault.devices === 0 && (
        <Alert>
          <MonitorSmartphoneIcon />
          <AlertTitle>{t("vaults.addFirstDevice")}</AlertTitle>
          <AlertDescription>
            <Button asChild size="sm" className="mt-2">
              <Link to="/devices/new" search={{ vault: vault.id }}>
                {t("devices.add")}
              </Link>
            </Button>
          </AlertDescription>
        </Alert>
      )}
      <Card>
        <CardHeader>
          <CardTitle>{t("vaults.summary")}</CardTitle>
        </CardHeader>
        <CardContent>
          <dl className="grid grid-cols-2 gap-4 sm:grid-cols-4">
            <Fact label={t("vaults.documents")}>{vault.stats?.doc_count ?? "—"}</Fact>
            <Fact label={t("vaults.size")}>{formatBytes(vault.stats?.active_size)}</Fact>
            <Fact label={t("vaults.createdAt")}>{formatDateTime(vault.created_at)}</Fact>
            <Fact label={t("vaults.lastReconciled")}>
              {vault.last_reconciled_at
                ? formatRelative(vault.last_reconciled_at)
                : t("common.never")}
            </Fact>
          </dl>
        </CardContent>
      </Card>
      <Devices vault={vault} />
      <Maintenance vault={vault} />
      <Collapsible>
        <CollapsibleTrigger asChild>
          <Button variant="ghost" className="group justify-self-start">
            {t("vaults.advanced")}
            <ChevronDownIcon className="transition-transform group-data-[state=open]:rotate-180" />
          </Button>
        </CollapsibleTrigger>
        <CollapsibleContent>
          <Card>
            <CardContent>
              <dl className="grid gap-4">
                <Fact label={t("vaults.database")}>
                  <code className="font-mono text-xs">{vault.couch_db}</code>
                </Fact>
                {vault.last_error && (
                  <Fact label={t("vaults.lastError")}>
                    <code className="font-mono text-xs break-all">{vault.last_error}</code>
                  </Fact>
                )}
              </dl>
              <Separator className="my-4" />
              <StorageAccounts vault={vault} />
            </CardContent>
          </Card>
        </CollapsibleContent>
      </Collapsible>
    </div>
  );
}
