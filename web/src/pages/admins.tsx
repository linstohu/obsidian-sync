import { zodResolver } from "@hookform/resolvers/zod";
import { useQuery } from "@tanstack/react-query";
import { PlusIcon, Trash2Icon } from "lucide-react";
import { useState } from "react";
import { useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { z } from "zod";
import { api, call } from "@/api/client";
import { adminsQuery } from "@/api/queries";
import { meQuery } from "@/auth/session";
import { Avatar } from "@/components/avatar";
import { Confirm } from "@/components/confirm";
import { ErrorAlert } from "@/components/error-alert";
import { PageHeader } from "@/components/page-header";
import { MIN_PASSWORD_CHARS } from "@/components/password-form";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import { copyText } from "@/lib/clipboard";
import { formatDateTime, formatRelative } from "@/lib/format";
import { adminName } from "@/lib/rules";
import { useAction } from "@/lib/use-action";

const schema = z.object({
  username: adminName,
  password: z.string().refine((v) => v === "" || v.length >= MIN_PASSWORD_CHARS),
});
type Values = z.infer<typeof schema>;

function CreateAdminDialog() {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [generated, setGenerated] = useState<{ name: string; password: string } | null>(null);
  const form = useForm<Values>({
    resolver: zodResolver(schema),
    defaultValues: { username: "", password: "" },
  });
  const create = useAction({
    run: (values: Values) =>
      call(
        api.POST("/api/admins", {
          body: { username: values.username, password: values.password || null },
        }),
      ),
    invalidates: [["admins"]],
    quiet: true,
    onSuccess: (result) => {
      toast.success(t("admins.created_toast", { name: result.admin.username }));
      form.reset();
      if (result.generated_password) {
        setGenerated({ name: result.admin.username, password: result.generated_password });
      } else {
        setOpen(false);
      }
    },
  });
  const errors = form.formState.errors;
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) {
          setGenerated(null);
          create.reset();
        }
      }}
    >
      <DialogTrigger asChild>
        <Button>
          <PlusIcon />
          {t("admins.add")}
        </Button>
      </DialogTrigger>
      <DialogContent>
        {generated ? (
          <div className="grid gap-4">
            <DialogHeader>
              <DialogTitle>{t("admins.generatedTitle", { name: generated.name })}</DialogTitle>
              <DialogDescription>{t("admins.generatedBody")}</DialogDescription>
            </DialogHeader>
            <div className="flex items-center gap-2">
              <code className="min-w-0 flex-1 rounded-md border bg-muted/50 px-2 py-1.5 font-mono text-sm break-all select-all">
                {generated.password}
              </code>
              <Button
                variant="outline"
                onClick={async () => {
                  if (await copyText(generated.password)) toast.success(t("devices.wizard.copied"));
                }}
              >
                {t("devices.wizard.copy")}
              </Button>
            </div>
            <DialogFooter>
              <Button onClick={() => setOpen(false)}>{t("devices.wizard.done")}</Button>
            </DialogFooter>
          </div>
        ) : (
          <form
            noValidate
            className="grid gap-4"
            onSubmit={form.handleSubmit((values) => create.mutate(values))}
          >
            <DialogHeader>
              <DialogTitle>{t("admins.add")}</DialogTitle>
            </DialogHeader>
            <FieldGroup>
              <Field data-invalid={!!errors.username}>
                <FieldLabel htmlFor="admin-username">{t("admins.username")}</FieldLabel>
                <Input
                  id="admin-username"
                  autoComplete="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  aria-invalid={!!errors.username}
                  {...form.register("username")}
                />
                {errors.username && (
                  <FieldDescription className="text-destructive">
                    {t("errors.invalid_username")}
                  </FieldDescription>
                )}
              </Field>
              <Field data-invalid={!!errors.password}>
                <FieldLabel htmlFor="admin-password">{t("admins.password")}</FieldLabel>
                <Input
                  id="admin-password"
                  type="password"
                  autoComplete="new-password"
                  aria-invalid={!!errors.password}
                  {...form.register("password")}
                />
                <FieldDescription className={errors.password ? "text-destructive" : undefined}>
                  {errors.password
                    ? t("errors.password_too_short", { min_length: MIN_PASSWORD_CHARS })
                    : t("admins.passwordHelp")}
                </FieldDescription>
              </Field>
            </FieldGroup>
            <ErrorAlert error={create.error} />
            <DialogFooter>
              <Button type="button" variant="outline" onClick={() => setOpen(false)}>
                {t("common.cancel")}
              </Button>
              <Button type="submit" disabled={create.isPending}>
                {t("admins.add")}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}

export function AdminsPage() {
  const { t } = useTranslation();
  const me = useQuery(meQuery);
  const admins = useQuery(adminsQuery);
  const remove = useAction({
    run: (id: string) => call(api.DELETE("/api/admins/{id}", { params: { path: { id } } })),
    invalidates: [["admins"]],
    onSuccess: () => {
      toast.success(t("admins.deleted"));
    },
  });
  return (
    <div className="grid gap-6">
      <PageHeader
        title={t("admins.title")}
        description={t("admins.description")}
        actions={<CreateAdminDialog />}
      />
      {admins.isPending ? (
        <Skeleton className="h-32" />
      ) : admins.isError ? (
        <ErrorAlert error={admins.error} />
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{t("admins.username")}</TableHead>
              <TableHead>{t("admins.lastLogin")}</TableHead>
              <TableHead>{t("admins.created")}</TableHead>
              <TableHead className="w-0">
                <span className="sr-only">{t("common.actions")}</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {admins.data.items.map((admin) => {
              const self = admin.id === me.data?.id;
              return (
                <TableRow key={admin.id}>
                  <TableCell>
                    <div className="flex flex-wrap items-center gap-2">
                      <Avatar seed={admin.id} className="size-6" />
                      <span className="font-medium">{admin.username}</span>
                      {self && <Badge variant="secondary">{t("admins.you")}</Badge>}
                      {admin.must_change_password && (
                        <Badge variant="warning">{t("admins.mustChange")}</Badge>
                      )}
                    </div>
                  </TableCell>
                  <TableCell label={t("admins.lastLogin")} className="text-sm">
                    {admin.last_login_at ? formatRelative(admin.last_login_at) : t("common.never")}
                  </TableCell>
                  <TableCell label={t("admins.created")} className="text-sm">
                    {formatDateTime(admin.created_at)}
                  </TableCell>
                  <TableCell>
                    {!self && (
                      <Confirm
                        trigger={
                          <Button
                            variant="ghost"
                            size="icon"
                            aria-label={`${t("admins.delete")} ${admin.username}`}
                            disabled={remove.isPending}
                          >
                            <Trash2Icon />
                          </Button>
                        }
                        title={t("admins.deleteTitle", { name: admin.username })}
                        description={t("admins.deleteBody")}
                        action={t("admins.delete")}
                        destructive
                        onConfirm={() => remove.mutate(admin.id)}
                      />
                    )}
                  </TableCell>
                </TableRow>
              );
            })}
          </TableBody>
        </Table>
      )}
    </div>
  );
}
