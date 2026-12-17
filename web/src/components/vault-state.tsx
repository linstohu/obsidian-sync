import { CircleAlertIcon, LoaderCircleIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import type { Schemas } from "@/api/client";
import { Badge } from "@/components/ui/badge";

const BUSY = new Set(["provisioning", "resetting", "deleting"]);

export function VaultState({
  vault,
}: {
  vault: Pick<Schemas["VaultSummary"], "state" | "last_error">;
}) {
  const { t } = useTranslation();
  if (vault.last_error) {
    return (
      <Badge variant="destructive">
        <CircleAlertIcon />
        {t("vaultState.failing")}
      </Badge>
    );
  }
  const known = ["provisioning", "ready", "disabled", "resetting", "deleting"].includes(
    vault.state,
  );
  const label = known ? t(`vaultState.${vault.state as "ready"}`) : vault.state;
  return (
    <Badge
      variant={vault.state === "ready" ? "success" : BUSY.has(vault.state) ? "info" : "secondary"}
    >
      {vault.state === "ready" && <span className="size-1.5 rounded-full bg-current" aria-hidden />}
      {BUSY.has(vault.state) && <LoaderCircleIcon className="animate-spin" />}
      {label}
    </Badge>
  );
}
