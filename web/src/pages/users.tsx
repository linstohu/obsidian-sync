import { zodResolver } from "@hookform/resolvers/zod";
import { useInfiniteQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { PlusIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { z } from "zod";
import { api, call, type Schemas } from "@/api/client";
import { usersListQuery } from "@/api/queries";
import { ErrorAlert } from "@/components/error-alert";
import { EmptyState, LoadMore } from "@/components/list-parts";
import { PageHeader } from "@/components/page-header";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Field, FieldDescription, FieldError, FieldGroup, FieldLabel } from "@/components/ui/field";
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
import { Textarea } from "@/components/ui/textarea";
import { displayText, noteText, userName } from "@/lib/rules";
import { useAction } from "@/lib/use-action";

export type User = Schemas["UserSummary"];

export function UserStatus({ status }: { status: string }) {
  const { t } = useTranslation();
  return (
    <Badge variant={status === "active" ? "secondary" : "outline"}>
      {status === "active" || status === "disabled" ? t(`userStatus.${status}`) : status}
    </Badge>
  );
}

const createSchema = z.object({
  name: userName,
  display_name: z.union([displayText, z.literal("")]),
  note: noteText,
});
type CreateValues = z.infer<typeof createSchema>;

export function CreateUserDialog({ trigger }: { trigger: ReactNode }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const [open, setOpen] = useState(false);
  const form = useForm<CreateValues>({
    resolver: zodResolver(createSchema),
    defaultValues: { name: "", display_name: "", note: "" },
  });
  const create = useAction({
    run: (values: CreateValues) =>
      call(
        api.POST("/api/users", {
          body: {
            name: values.name,
            display_name: values.display_name || null,
            note: values.note || null,
          },
        }),
      ),
    invalidates: [["users"]],
    quiet: true,
    onSuccess: async (user) => {
      toast.success(t("users.created", { name: user.name }));
      setOpen(false);
      form.reset();
      await navigate({ to: "/users/$userId", params: { userId: user.id } });
    },
  });
  const errors = form.formState.errors;
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogTrigger asChild>{trigger}</DialogTrigger>
      <DialogContent>
        <form
          noValidate
          className="grid gap-4"
          onSubmit={form.handleSubmit((values) => create.mutate(values))}
        >
          <DialogHeader>
            <DialogTitle>{t("users.create")}</DialogTitle>
          </DialogHeader>
          <FieldGroup>
            <Field data-invalid={!!errors.name}>
              <FieldLabel htmlFor="user-name">{t("users.name")}</FieldLabel>
              <Input
                id="user-name"
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
                aria-invalid={!!errors.name}
                {...form.register("name")}
              />
              <FieldDescription>{t("users.nameHelp")}</FieldDescription>
            </Field>
            <Field data-invalid={!!errors.display_name}>
              <FieldLabel htmlFor="user-display">{t("users.displayName")}</FieldLabel>
              <Input id="user-display" autoComplete="off" {...form.register("display_name")} />
            </Field>
            <Field>
              <FieldLabel htmlFor="user-note">{t("users.note")}</FieldLabel>
              <Textarea id="user-note" rows={2} {...form.register("note")} />
            </Field>
          </FieldGroup>
          {errors.name && <FieldError>{t("users.nameHelp")}</FieldError>}
          <ErrorAlert error={create.error} />
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={create.isPending}>
              {t("users.create")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function UsersPage() {
  const { t } = useTranslation();
  const users = useInfiniteQuery(usersListQuery);
  const rows = users.data?.pages.flatMap((page) => page.items) ?? [];
  const createButton = (
    <Button>
      <PlusIcon />
      {t("users.create")}
    </Button>
  );
  return (
    <div className="grid gap-6">
      <PageHeader
        title={t("users.title")}
        description={t("users.description")}
        actions={<CreateUserDialog trigger={createButton} />}
      />
      {users.isPending ? (
        <Skeleton className="h-40" />
      ) : users.isError ? (
        <ErrorAlert error={users.error} />
      ) : rows.length === 0 ? (
        <EmptyState
          message={t("users.empty")}
          action={<CreateUserDialog trigger={createButton} />}
        />
      ) : (
        <>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{t("users.displayName")}</TableHead>
                <TableHead>{t("users.name")}</TableHead>
                <TableHead>{t("users.status")}</TableHead>
                <TableHead className="text-right">{t("users.vaults")}</TableHead>
                <TableHead className="text-right">{t("users.devices")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {rows.map((user) => (
                <TableRow key={user.id}>
                  <TableCell>
                    <Link
                      to="/users/$userId"
                      params={{ userId: user.id }}
                      className="font-medium hover:underline"
                    >
                      {user.display_name}
                    </Link>
                  </TableCell>
                  <TableCell label={t("users.name")} className="font-mono text-xs">
                    {user.name}
                  </TableCell>
                  <TableCell label={t("users.status")}>
                    <UserStatus status={user.status} />
                  </TableCell>
                  <TableCell label={t("users.vaults")} className="text-right tabular-nums">
                    {user.vaults}
                  </TableCell>
                  <TableCell label={t("users.devices")} className="text-right tabular-nums">
                    {user.devices}
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
          <LoadMore {...users} />
        </>
      )}
    </div>
  );
}
