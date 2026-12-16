import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { PlusIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { Schemas } from "@/api/client";
import {
  devicesListQuery,
  lockoutsQuery,
  unresolvedAlertsQuery,
  vaultsListQuery,
} from "@/api/queries";
import { DevicePresence } from "@/components/device-presence";
import { ErrorAlert } from "@/components/error-alert";
import { EmptyState, LoadMore } from "@/components/list-parts";
import { LockoutStatus } from "@/components/lockout";
import { PageHeader } from "@/components/page-header";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { deviceLockouts, leakedDevices } from "@/lib/security";
import { useNow } from "@/lib/use-now";
import { cn } from "@/lib/utils";
import { useUsersBrief } from "./vaults";

export type DeviceSearch = {
  vault?: string;
  status?: "active" | "disabled";
  online?: boolean;
};

export function validateDeviceSearch(search: Record<string, unknown>): DeviceSearch {
  const out: DeviceSearch = {};
  if (typeof search.vault === "string") out.vault = search.vault;
  if (search.status === "active" || search.status === "disabled") out.status = search.status;
  if (typeof search.online === "boolean") out.online = search.online;
  return out;
}

export function DeviceTable({
  devices,
  showVault,
  showOwner,
}: {
  devices: Schemas["DeviceView"][];
  showVault: boolean;
  showOwner: boolean;
}) {
  const { t } = useTranslation();
  const now = useNow();
  const lockouts = useQuery(lockoutsQuery).data ?? [];
  const leaked = leakedDevices(useQuery(unresolvedAlertsQuery).data?.items ?? []);
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{t("devices.name")}</TableHead>
          {showVault && <TableHead>{t("devices.vault")}</TableHead>}
          {showOwner && <TableHead>{t("devices.owner")}</TableHead>}
          <TableHead>{t("devices.access")}</TableHead>
          <TableHead className="text-right">{t("devices.lastSeen")}</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {devices.map((device) => (
          <TableRow
            key={device.id}
            className={cn(leaked.has(device.id) && "bg-destructive/5 hover:bg-destructive/10")}
          >
            <TableCell>
              <Link
                to="/devices/$deviceId"
                params={{ deviceId: device.id }}
                className="font-medium hover:underline"
              >
                {device.name}
              </Link>
              {leaked.has(device.id) && (
                <Badge variant="destructive" className="ml-2">
                  {t("security.leakBadge")}
                </Badge>
              )}
              <div className="font-mono text-xs text-muted-foreground">{device.login}</div>
              {deviceLockouts(lockouts, device.login, now)
                .slice(0, 1)
                .map((lockout) => (
                  <div key={lockout.key}>
                    <LockoutStatus lockout={lockout} now={now} />
                  </div>
                ))}
            </TableCell>
            {showVault && (
              <TableCell label={t("devices.vault")}>
                <Link
                  to="/vaults/$vaultId"
                  params={{ vaultId: device.vault_id }}
                  className="hover:underline"
                >
                  {device.vault_name}
                </Link>
              </TableCell>
            )}
            {showOwner && <TableCell label={t("devices.owner")}>{device.user_name}</TableCell>}
            <TableCell label={t("devices.access")} className="text-sm">
              {device.access === "read_only" ? t("devices.readOnly") : t("devices.readWrite")}
            </TableCell>
            <TableCell label={t("devices.lastSeen")} className="text-right">
              <DevicePresence device={device} />
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

export function DevicesPage({ search }: { search: DeviceSearch }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const users = useUsersBrief();
  const vaults = useInfiniteQuery(vaultsListQuery());
  const vaultChoices = vaults.data?.pages.flatMap((page) => page.items) ?? [];
  const devices = useInfiniteQuery(
    devicesListQuery({ vaultId: search.vault, status: search.status, online: search.online }),
  );
  const rows = devices.data?.pages.flatMap((page) => page.items) ?? [];
  const setSearch = (next: DeviceSearch) => navigate({ to: "/devices", search: next });
  const presence = search.online === undefined ? "any" : search.online ? "online" : "offline";
  const add = (
    <Button asChild>
      <Link to="/devices/new" search={search.vault ? { vault: search.vault } : {}}>
        <PlusIcon />
        {t("devices.add")}
      </Link>
    </Button>
  );
  return (
    <div className="grid gap-6">
      <PageHeader title={t("devices.title")} description={t("devices.description")} actions={add} />
      <div className="flex flex-wrap gap-2">
        <Select
          value={search.vault ?? "all"}
          onValueChange={(value) => {
            const { vault: _drop, ...rest } = search;
            void setSearch(value === "all" ? rest : { ...rest, vault: value });
          }}
        >
          <SelectTrigger className="w-56" aria-label={t("devices.vault")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="all">
              {t("devices.vault")}: {t("list.all")}
            </SelectItem>
            {vaultChoices.map((vault) => (
              <SelectItem key={vault.id} value={vault.id}>
                {vault.name}
                {users.single ? "" : ` · ${vault.user_name}`}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        <Select
          value={search.status ?? "any"}
          onValueChange={(value) => {
            const { status: _drop, ...rest } = search;
            void setSearch(
              value === "any" ? rest : { ...rest, status: value as "active" | "disabled" },
            );
          }}
        >
          <SelectTrigger className="w-40" aria-label={t("devices.status")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="any">{t("devices.anyStatus")}</SelectItem>
            <SelectItem value="active">{t("userStatus.active")}</SelectItem>
            <SelectItem value="disabled">{t("userStatus.disabled")}</SelectItem>
          </SelectContent>
        </Select>
        <Select
          value={presence}
          onValueChange={(value) => {
            const { online: _drop, ...rest } = search;
            void setSearch(value === "any" ? rest : { ...rest, online: value === "online" });
          }}
        >
          <SelectTrigger className="w-40" aria-label={t("devices.online")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="any">{t("devices.anyPresence")}</SelectItem>
            <SelectItem value="online">{t("devices.onlyOnline")}</SelectItem>
            <SelectItem value="offline">{t("devices.onlyOffline")}</SelectItem>
          </SelectContent>
        </Select>
      </div>
      {devices.isPending ? (
        <Skeleton className="h-40" />
      ) : devices.isError ? (
        <ErrorAlert error={devices.error} />
      ) : rows.length === 0 ? (
        <EmptyState message={t("devices.empty")} action={add} />
      ) : (
        <>
          <DeviceTable devices={rows} showVault={!search.vault} showOwner={!users.single} />
          <LoadMore {...devices} />
        </>
      )}
    </div>
  );
}
