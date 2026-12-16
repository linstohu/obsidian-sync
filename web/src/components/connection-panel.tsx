import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  CheckIcon,
  CircleCheckIcon,
  CopyIcon,
  ExternalLinkIcon,
  LoaderCircleIcon,
  ShieldAlertIcon,
} from "lucide-react";
import { QRCodeSVG } from "qrcode.react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { api, call, type Schemas } from "@/api/client";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { useAdminEvent } from "@/events/stream";
import { copyText } from "@/lib/clipboard";
import { formatRelative } from "@/lib/format";
import { liveSyncQrLink } from "@/lib/livesync-qr";

type Connection = Schemas["Connection"];
type Device = Schemas["DeviceView"];

function CopyField({
  label,
  value,
  secret = false,
}: {
  label: string;
  value: string;
  secret?: boolean;
}) {
  const { t } = useTranslation();
  const [copied, setCopied] = useState(false);
  return (
    <div className="grid gap-1">
      <span className="text-xs text-muted-foreground">{label}</span>
      <div className="flex items-center gap-2">
        <code
          className={
            "min-w-0 flex-1 rounded-md border bg-muted/50 px-2 py-1.5 font-mono text-sm break-all" +
            (secret ? " select-all" : "")
          }
        >
          {value}
        </code>
        <Button
          type="button"
          variant="outline"
          size="icon"
          aria-label={`${t("devices.wizard.copy")}: ${label}`}
          onClick={async () => {
            if (await copyText(value)) {
              setCopied(true);
              setTimeout(() => setCopied(false), 1500);
            }
          }}
        >
          {copied ? <CheckIcon /> : <CopyIcon />}
        </Button>
      </div>
    </div>
  );
}

const MOBILE = new Set(["iphone", "ipad", "android"]);

/**
 * docs/06 §3.3 steps 2 and 3: the connection, shown once, then waiting for
 * the device. `since` is the server time the token was issued; a device
 * seen at or after it has used this token.
 */
export function ConnectionPanel({
  connection,
  device,
  onWaiting,
}: {
  connection: Connection;
  device: Device;
  onWaiting?: () => void;
}) {
  const { t } = useTranslation();
  const [waiting, setWaiting] = useState(false);
  const link = liveSyncQrLink(connection);
  const fields: [string, string][] = [
    [t("devices.wizard.serverUrl"), connection.server_url],
    [t("devices.wizard.database"), connection.database],
    [t("devices.wizard.username"), connection.username],
    [t("devices.wizard.password"), connection.password],
  ];
  const mobile = device.platform ? MOBILE.has(device.platform) : true;

  if (waiting) return <WaitForDevice device={device} />;
  return (
    <div className="grid gap-6">
      <Alert>
        <ShieldAlertIcon />
        <AlertDescription className="font-medium text-foreground">
          {t("devices.wizard.tokenOnce")}
        </AlertDescription>
      </Alert>
      <div className="grid gap-6 md:grid-cols-[auto_1fr]">
        <Card className={mobile ? "" : "md:order-2"}>
          <CardHeader>
            <CardTitle>{t("devices.wizard.scanTitle")}</CardTitle>
            <CardDescription className="max-w-xs">{t("devices.wizard.scanBody")}</CardDescription>
          </CardHeader>
          <CardContent className="grid justify-items-center gap-4">
            <div className="rounded-lg bg-white p-3">
              <QRCodeSVG
                value={link}
                size={224}
                level="M"
                marginSize={0}
                title={t("devices.wizard.scanTitle")}
              />
            </div>
            <div className="grid gap-1 text-center">
              <Button asChild variant="outline" size="sm">
                <a href={link}>
                  <ExternalLinkIcon />
                  {t("devices.wizard.openHere")}
                </a>
              </Button>
              <span className="max-w-xs text-xs text-muted-foreground">
                {t("devices.wizard.openHereBody")}
              </span>
            </div>
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle>{t("devices.wizard.manualTitle")}</CardTitle>
            <CardDescription>{t("devices.wizard.manualBody")}</CardDescription>
          </CardHeader>
          <CardContent className="grid gap-3">
            {fields.map(([label, value]) => (
              <CopyField
                key={label}
                label={label}
                value={value}
                secret={label === t("devices.wizard.password")}
              />
            ))}
            <Button
              type="button"
              variant="secondary"
              className="justify-self-start"
              onClick={async () => {
                const text = fields.map(([label, value]) => `${label}: ${value}`).join("\n");
                if (await copyText(text)) toast.success(t("devices.wizard.copied"));
              }}
            >
              <CopyIcon />
              {t("devices.wizard.copyAll")}
            </Button>
          </CardContent>
        </Card>
      </div>
      <p className="text-sm text-muted-foreground">{t("devices.wizard.e2ee")}</p>
      <Button
        className="justify-self-end"
        onClick={() => {
          setWaiting(true);
          onWaiting?.();
        }}
      >
        {t("devices.wizard.next")}
      </Button>
    </div>
  );
}

function WaitForDevice({ device }: { device: Device }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const since = device.token_rotated_at;
  const key = ["devices", "one", device.id];
  const current = useQuery({
    queryKey: key,
    queryFn: () => call(api.GET("/api/devices/{id}", { params: { path: { id: device.id } } })),
    // The event stream normally reports the connection; this covers a
    // missed event, e.g. across a reconnect.
    refetchInterval: (query) => (seen(query.state.data, since) ? false : 10_000),
  });
  const refresh = () => queryClient.invalidateQueries({ queryKey: key });
  useAdminEvent("device.connected", (data) => {
    if (data.device_id === device.id) void refresh();
  });
  useAdminEvent("device.presence", (data) => {
    if (data.device_id === device.id) void refresh();
  });

  const latest = current.data;
  if (latest && seen(latest, since)) {
    return (
      <div
        className="flex flex-col items-center gap-3 rounded-lg border p-10 text-center"
        role="status"
      >
        <CircleCheckIcon className="size-10 text-emerald-700 dark:text-emerald-400" />
        <p className="text-lg font-medium">
          {t("devices.wizard.connected")}
          {latest.last_ip && ` · ${t("devices.wizard.connectedFrom", { ip: latest.last_ip })}`}
          {latest.last_seen_at && ` · ${formatRelative(latest.last_seen_at)}`}
        </p>
      </div>
    );
  }
  return (
    <div
      className="flex flex-col items-center gap-3 rounded-lg border border-dashed p-10 text-center"
      role="status"
    >
      <LoaderCircleIcon className="size-8 animate-spin text-muted-foreground" />
      <p className="font-medium">{t("devices.wizard.waiting")}</p>
      <p className="max-w-md text-sm text-muted-foreground">{t("devices.wizard.waitingBody")}</p>
    </div>
  );
}

function seen(device: Device | undefined, since: number): boolean {
  if (!device) return false;
  return (device.last_seen_at ?? 0) >= since || (device.first_seen_at ?? 0) >= since;
}
