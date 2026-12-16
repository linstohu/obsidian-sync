import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { api, call } from "@/api/client";
import { ReauthCancelled, useReauth } from "@/auth/reauth";
import { meQuery } from "@/auth/session";
import { Confirm } from "@/components/confirm";
import { ErrorAlert } from "@/components/error-alert";
import { PageHeader } from "@/components/page-header";
import { PasswordForm } from "@/components/password-form";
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
import { errorMessage } from "@/i18n";
import { formatDateTime, formatRelative } from "@/lib/format";

const sessionsQuery = {
  queryKey: ["sessions"],
  queryFn: () => call(api.GET("/api/auth/sessions")),
};

/** Shortens a user agent to "Firefox on macOS"-like text. */
export function describeAgent(agent: string | null | undefined): string | null {
  if (!agent) return null;
  const browser = /Edg\//.test(agent)
    ? "Edge"
    : /Firefox\//.test(agent)
      ? "Firefox"
      : /Chrome\//.test(agent)
        ? "Chrome"
        : /Safari\//.test(agent)
          ? "Safari"
          : null;
  const os = /iPhone|iPad/.test(agent)
    ? "iOS"
    : /Android/.test(agent)
      ? "Android"
      : /Mac OS X|Macintosh/.test(agent)
        ? "macOS"
        : /Windows/.test(agent)
          ? "Windows"
          : /Linux/.test(agent)
            ? "Linux"
            : null;
  if (browser && os) return `${browser} · ${os}`;
  return browser ?? os ?? agent.slice(0, 40);
}

function Sessions() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const reauth = useReauth();
  const sessions = useQuery(sessionsQuery);
  const end = useMutation({
    mutationFn: (id: string) =>
      reauth(() => call(api.DELETE("/api/auth/sessions/{id}", { params: { path: { id } } }))),
    onSuccess: () => {
      toast.success(t("account.ended"));
      return queryClient.invalidateQueries({ queryKey: sessionsQuery.queryKey });
    },
    onError: (error) => {
      if (!(error instanceof ReauthCancelled)) toast.error(errorMessage(error));
    },
  });

  return (
    <Card>
      <CardHeader>
        <CardTitle>{t("account.sessions")}</CardTitle>
        <CardDescription>{t("account.sessionsBody")}</CardDescription>
      </CardHeader>
      <CardContent>
        {sessions.isPending ? (
          <Skeleton className="h-24" />
        ) : sessions.isError ? (
          <ErrorAlert error={sessions.error} />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{t("account.device")}</TableHead>
                <TableHead>{t("account.address")}</TableHead>
                <TableHead>{t("account.started")}</TableHead>
                <TableHead>{t("account.lastSeen")}</TableHead>
                <TableHead>
                  <span className="sr-only">{t("common.actions")}</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {sessions.data.map((session) => (
                <TableRow key={session.id}>
                  <TableCell>
                    <span className="flex items-center gap-2">
                      {describeAgent(session.user_agent) ?? t("common.unknown")}
                      {session.current && <Badge variant="secondary">{t("common.current")}</Badge>}
                    </span>
                  </TableCell>
                  <TableCell label={t("account.address")} className="font-mono text-xs">
                    {session.ip}
                  </TableCell>
                  <TableCell label={t("account.started")}>
                    {formatDateTime(session.created_at)}
                  </TableCell>
                  <TableCell label={t("account.lastSeen")}>
                    {formatRelative(session.last_seen_at)}
                  </TableCell>
                  <TableCell className="text-right">
                    {!session.current && (
                      <Confirm
                        trigger={
                          <Button variant="ghost" size="sm" disabled={end.isPending}>
                            {t("account.end")}
                          </Button>
                        }
                        title={t("account.end")}
                        description={t("account.endConfirm")}
                        action={t("account.end")}
                        destructive
                        onConfirm={() => end.mutate(session.id)}
                      />
                    )}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </CardContent>
    </Card>
  );
}

export function AccountPage() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const me = useQuery(meQuery).data;
  return (
    <div className="grid gap-6">
      <PageHeader
        title={t("account.title")}
        description={me ? t("account.signedInAs", { username: me.username }) : undefined}
      />
      <Card>
        <CardHeader>
          <CardTitle>{t("password.changeTitle")}</CardTitle>
          <CardDescription>{t("password.changeBody")}</CardDescription>
        </CardHeader>
        <CardContent className="max-w-md">
          <PasswordForm
            onChanged={() => {
              toast.success(t("password.changed"));
              return queryClient.invalidateQueries({ queryKey: sessionsQuery.queryKey });
            }}
          />
        </CardContent>
      </Card>
      <Sessions />
    </div>
  );
}
