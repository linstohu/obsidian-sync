import { useTranslation } from "react-i18next";
import type { Schemas } from "@/api/client";
import { Badge } from "@/components/ui/badge";
import { formatRelative } from "@/lib/format";

export function DevicePresence({ device }: { device: Schemas["DeviceView"] }) {
  const { t } = useTranslation();
  if (device.status === "disabled") {
    return <Badge variant="outline">{t("userStatus.disabled")}</Badge>;
  }
  if (device.online) {
    return (
      <Badge variant="secondary">
        <span className="size-2 rounded-full bg-emerald-500" aria-hidden />
        {t("devices.online")}
      </Badge>
    );
  }
  return (
    <span className="text-sm text-muted-foreground">
      {device.last_seen_at ? formatRelative(device.last_seen_at) : t("common.never")}
    </span>
  );
}
