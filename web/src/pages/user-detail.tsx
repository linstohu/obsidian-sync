import { zodResolver } from "@hookform/resolvers/zod";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { PencilIcon, PlusIcon } from "lucide-react";
import { useState } from "react";
import { useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { z } from "zod";
import { ApiError, api, call } from "@/api/client";
import { userQuery, vaultsListQuery } from "@/api/queries";
import { DangerDialog } from "@/components/danger-dialog";
import { ErrorAlert } from "@/components/error-alert";
import { HistoryLink } from "@/components/history-link";
import { EmptyState, LoadMore } from "@/components/list-parts";
import { PageHeader } from "@/components/page-header";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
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
import { Skeleton } from "@/components/ui/skeleton";
import { Textarea } from "@/components/ui/textarea";
import { displayText, noteText } from "@/lib/rules";
import { useAction } from "@/lib/use-action";
import { type User, UserStatus } from "./users";
import { CreateVaultDialog, VaultTable } from "./vaults";

const editSchema = z.object({ display_name: displayText, note: noteText });
type EditValues = z.infer<typeof editSchema>;

function EditUserDialog({ user }: { user: User }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const form = useForm<EditValues>({
    resolver: zodResolver(editSchema),
    values: { display_name: user.display_name, note: user.note ?? "" },
  });
  const save = useAction({
    run: (values: EditValues) =>
      call(
        api.PATCH("/api/users/{id}", {
          params: { path: { id: user.id } },
          body: { display_name: values.display_name, note: values.note || null },
        }),
      ),
    invalidates: [["users"], ["vaults"], ["devices"]],
    quiet: true,
    onSuccess: () => {
      toast.success(t("users.saved"));
      setOpen(false);
    },
  });
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>
        <Button variant="outline">
          <PencilIcon />
          {t("users.edit")}
        </Button>
      </DialogTrigger>
      <DialogContent>
        <form
          noValidate
          className="grid gap-4"
          onSubmit={form.handleSubmit((values) => save.mutate(values))}
        >
          <DialogHeader>
            <DialogTitle>{t("users.edit")}</DialogTitle>
          </DialogHeader>
          <FieldGroup>
            <Field data-invalid={!!form.formState.errors.display_name}>
              <FieldLabel htmlFor="edit-display">{t("users.displayName")}</FieldLabel>
              <Input id="edit-display" autoComplete="off" {...form.register("display_name")} />
            </Field>
            <Field>
              <FieldLabel htmlFor="edit-note">{t("users.note")}</FieldLabel>
              <Textarea id="edit-note" rows={3} {...form.register("note")} />
            </Field>
          </FieldGroup>
          <ErrorAlert error={save.error} />
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={save.isPending}>
              {t("common.save")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

function Vaults({ user }: { user: User }) {
  const { t } = useTranslation();
  const vaults = useInfiniteQuery(vaultsListQuery(user.id));
  const rows = vaults.data?.pages.flatMap((page) => page.items) ?? [];
  const create = (
    <CreateVaultDialog
      userId={user.id}
      trigger={
        <Button variant="outline" size="sm">
          <PlusIcon />
          {t("vaults.create")}
        </Button>
      }
    />
  );
  return (
    <Card>
      <CardHeader className="flex flex-row items-center justify-between">
        <CardTitle>{t("users.ownedVaults")}</CardTitle>
        {rows.length > 0 && create}
      </CardHeader>
      <CardContent>
        {vaults.isPending ? (
          <Skeleton className="h-16" />
        ) : vaults.isError ? (
          <ErrorAlert error={vaults.error} />
        ) : rows.length === 0 ? (
          <EmptyState message={t("vaults.empty")} action={create} />
        ) : (
          <>
            <VaultTable vaults={rows} showOwner={false} />
            <LoadMore {...vaults} />
          </>
        )}
      </CardContent>
    </Card>
  );
}

export function UserDetailPage({ userId }: { userId: string }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const query = useQuery(userQuery(userId));
  const setStatus = useAction({
    run: (status: "active" | "disabled") =>
      call(api.PATCH("/api/users/{id}", { params: { path: { id: userId } }, body: { status } })),
    invalidates: [["users"], ["devices"]],
    onSuccess: (_, status) => {
      if (status === "disabled") {
        toast.success(t("users.disabledToast"), {
          action: { label: t("vaults.undo"), onClick: () => setStatus.mutate("active") },
        });
      } else {
        toast.success(t("users.enabledToast"));
      }
    },
  });
  const remove = useAction({
    run: () => call(api.DELETE("/api/users/{id}", { params: { path: { id: userId } } })),
    invalidates: [["users"], ["overview"]],
    leaves: true,
    onSuccess: async () => {
      toast.success(t("users.deleted"));
      await navigate({ to: "/users" });
    },
  });

  const back = (
    <Link to="/users" className="text-sm text-muted-foreground hover:underline">
      ← {t("users.back")}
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
  const user = query.data;
  return (
    <div className="grid gap-6">
      {back}
      <PageHeader
        title={user.display_name}
        description={user.note ?? undefined}
        actions={
          <>
            <HistoryLink kind="user" id={user.id} />
            <EditUserDialog user={user} />
          </>
        }
      />
      <div className="-mt-4 flex items-center gap-2">
        <code className="font-mono text-xs text-muted-foreground">{user.name}</code>
        <UserStatus status={user.status} />
      </div>
      <Vaults user={user} />
      <Card>
        <CardHeader>
          <CardTitle>{t("vaults.maintenance")}</CardTitle>
        </CardHeader>
        <CardContent className="flex flex-wrap gap-2">
          {user.status === "disabled" ? (
            <Button
              variant="outline"
              disabled={setStatus.isPending}
              onClick={() => setStatus.mutate("active")}
            >
              {t("users.enable")}
            </Button>
          ) : (
            <Button
              variant="outline"
              disabled={setStatus.isPending}
              onClick={() => setStatus.mutate("disabled")}
            >
              {t("users.disable")}
            </Button>
          )}
          <DangerDialog
            trigger={<Button variant="destructive">{t("users.delete")}</Button>}
            title={t("users.delete")}
            description={t("users.deleteBody")}
            confirmName={user.name}
            action={t("users.delete")}
            busy={remove.isPending}
            onConfirm={() => remove.mutateAsync(undefined)}
          />
        </CardContent>
      </Card>
    </div>
  );
}
