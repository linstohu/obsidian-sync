import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { api, call } from "@/api/client";
import { Button } from "@/components/ui/button";
import { type Lockout, lockoutSubject, minutesLeft } from "@/lib/security";
import { useAction } from "@/lib/use-action";

export function LiftLockout({ lockout }: { lockout: Lockout }) {
  const { t } = useTranslation();
  const lift = useAction({
    run: (key: string) =>
      call(api.DELETE("/api/security/lockouts/{key}", { params: { path: { key } } })),
    invalidates: [["lockouts"]],
    onSuccess: () => {
      toast.success(t("security.lifted"));
    },
  });
  return (
    <Button
      size="sm"
      variant="outline"
      disabled={lift.isPending}
      onClick={() => lift.mutate(lockout.key)}
    >
      {t("security.lift")}
    </Button>
  );
}

/** "Locked · 4 min left", with the reason. */
export function LockoutStatus({ lockout, now }: { lockout: Lockout; now: number }) {
  const { t } = useTranslation();
  const subject = lockoutSubject(lockout.key);
  return (
    <span className="text-sm">
      <span className="font-medium text-destructive">
        {t("security.lockedFor", { count: minutesLeft(lockout.until, now) })}
      </span>
      <span className="text-muted-foreground">
        {" · "}
        {subject.kind === "sync_login"
          ? t("security.reason_sync_login", { ip: subject.ip })
          : subject.kind === "sync_ip"
            ? t("security.reason_sync_ip")
            : subject.kind === "admin_login"
              ? t("security.reason_admin_login")
              : lockout.key}
      </span>
    </span>
  );
}
