import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { api, call } from "@/api/client";
import { meQuery } from "@/auth/session";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { alertTitle, severityLabel } from "@/lib/describe";
import { formatRelative } from "@/lib/format";
import type { AlertRow } from "@/lib/security";
import { useAction } from "@/lib/use-action";

const linkClass = "text-sm font-medium underline underline-offset-4";

/** The device an alert is about, by name when it still exists. */
function DeviceName({ id }: { id: string }) {
  const device = useQuery({
    queryKey: ["devices", "one", id],
    queryFn: () => call(api.GET("/api/devices/{id}", { params: { path: { id } } })),
    retry: false,
  });
  return device.data ? <span className="text-sm">{device.data.name}</span> : null;
}

function LeakActions({ deviceId }: { deviceId: string }) {
  const { t } = useTranslation();
  const disable = useAction({
    run: (status: "active" | "disabled") =>
      call(
        api.PATCH("/api/devices/{id}", { params: { path: { id: deviceId } }, body: { status } }),
      ),
    invalidates: [["devices"], ["overview"]],
    onSuccess: (_, status) => {
      if (status === "disabled") {
        toast.success(t("devices.disabledToast"), {
          action: { label: t("vaults.undo"), onClick: () => disable.mutate("active") },
        });
      }
    },
  });
  return (
    <>
      <Link to="/devices/$deviceId" params={{ deviceId }} className={linkClass}>
        {t("security.rotateToken")}
      </Link>
      <Button
        size="sm"
        variant="outline"
        disabled={disable.isPending}
        onClick={() => disable.mutate("disabled")}
      >
        {t("devices.disable")}
      </Button>
    </>
  );
}

/** What can be done about an alert (docs/06 §3.5), besides acknowledging it. */
function Remedy({ alert }: { alert: AlertRow }) {
  const { t } = useTranslation();
  const me = useQuery(meQuery);
  const target = alert.target_id ?? undefined;
  switch (alert.kind) {
    case "token_suspected_leak":
      return target ? <LeakActions deviceId={target} /> : null;
    case "admin_login_new_ip":
      return target && target === me.data?.id ? (
        <Link to="/settings/account" className={linkClass}>
          {t("security.viewSessions")}
        </Link>
      ) : (
        <Link to="/settings/admins" className={linkClass}>
          {t("security.viewAdmins")}
        </Link>
      );
    case "admin_login_surge":
      return (
        <Link to="/security" className={linkClass}>
          {t("security.viewLockouts")}
        </Link>
      );
    case "breaker_open":
    case "couchdb_unavailable":
    case "insecure_sync_url":
      return (
        <Link to="/settings/system" className={linkClass}>
          {t("security.viewDetails")}
        </Link>
      );
    default:
      return alert.target_kind === "vault" && target ? (
        <Link to="/vaults/$vaultId" params={{ vaultId: target }} className={linkClass}>
          {t("security.viewVault")}
        </Link>
      ) : null;
  }
}

export function AlertItem({ alert }: { alert: AlertRow }) {
  const { t } = useTranslation();
  const ack = useAction({
    run: (id: string) => call(api.POST("/api/alerts/{id}/ack", { params: { path: { id } } })),
    invalidates: [["alerts"], ["overview"]],
    onSuccess: () => {
      toast.success(t("overview.acknowledged"));
    },
  });
  const resolved = alert.resolved_at != null;
  return (
    <li className="flex flex-wrap items-center gap-x-3 gap-y-2">
      <Badge variant={alert.severity === "critical" && !resolved ? "destructive" : "secondary"}>
        {severityLabel(alert.severity)}
      </Badge>
      <span className="font-medium">{alertTitle(alert.kind)}</span>
      {alert.target_kind === "device" && alert.target_id && <DeviceName id={alert.target_id} />}
      <span className="text-sm text-muted-foreground">
        {formatRelative(alert.last_at)} · {t("overview.times", { count: alert.count })}
        {resolved && ` · ${t("security.resolved")}`}
        {!resolved && alert.acked_at != null && ` · ${t("security.acked")}`}
      </span>
      <div className="ml-auto flex flex-wrap items-center gap-3">
        {!resolved && <Remedy alert={alert} />}
        {alert.acked_at == null && !resolved && (
          <Button
            size="sm"
            variant="outline"
            disabled={ack.isPending}
            onClick={() => ack.mutate(alert.id)}
          >
            {t("overview.acknowledge")}
          </Button>
        )}
      </div>
    </li>
  );
}
