import { zodResolver } from "@hookform/resolvers/zod";
import { useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { PlusIcon } from "lucide-react";
import { type ReactNode, useState } from "react";
import { Controller, useForm } from "react-hook-form";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { z } from "zod";
import { api, call, type Schemas } from "@/api/client";
import { usersBriefQuery, vaultsListQuery } from "@/api/queries";
import { ErrorAlert } from "@/components/error-alert";
import { EmptyState, LoadMore } from "@/components/list-parts";
import { PageHeader } from "@/components/page-header";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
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
import { VaultState } from "@/components/vault-state";
import { formatRelative } from "@/lib/format";
import { displayText, userName } from "@/lib/rules";
import { useAction } from "@/lib/use-action";

type Vault = Schemas["VaultView"];

/** Users for owner pickers; `single` when the user level is folded away. */
export function useUsersBrief() {
  const users = useQuery(usersBriefQuery);
  const items = users.data?.items ?? [];
  return { ...users, items, single: users.isSuccess && items.length <= 1 };
}

const schema = z.object({
  name: displayText,
  userId: z.string(),
  ownerName: z.string(),
});
type Values = z.infer<typeof schema>;

/**
 * docs/06 §3.2. With no user yet, the owner is created on the way; with
 * one user, the owner is not asked.
 */
export function CreateVaultDialog({
  trigger,
  userId,
  open: controlledOpen,
  onOpenChange,
}: {
  /** Omitted when the dialog is opened from elsewhere, e.g. the command palette. */
  trigger?: ReactNode;
  /** Preselected owner, e.g. from a user's page. */
  userId?: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const users = useUsersBrief();
  const [ownOpen, setOwnOpen] = useState(false);
  const open = controlledOpen ?? ownOpen;
  const setOpen = onOpenChange ?? setOwnOpen;
  const noUsers = users.isSuccess && users.items.length === 0;
  const form = useForm<Values>({
    resolver: zodResolver(
      schema.superRefine((values, ctx) => {
        if (noUsers && !userName.safeParse(values.ownerName).success) {
          ctx.addIssue({ code: "custom", path: ["ownerName"], message: "owner" });
        }
        if (!noUsers && !values.userId && users.items.length > 1) {
          ctx.addIssue({ code: "custom", path: ["userId"], message: "owner" });
        }
      }),
    ),
    defaultValues: { name: "", userId: userId ?? "", ownerName: "" },
  });
  const create = useAction({
    run: async (values: Values) => {
      let owner = values.userId || users.items[0]?.id || "";
      if (noUsers) {
        const user = await call(api.POST("/api/users", { body: { name: values.ownerName } }));
        owner = user.id;
      }
      return call(api.POST("/api/vaults", { body: { user_id: owner, name: values.name } }));
    },
    invalidates: [["vaults"], ["users"], ["overview"]],
    quiet: true,
    onSuccess: async (vault) => {
      toast.success(t("vaults.created", { name: vault.name }));
      setOpen(false);
      form.reset();
      await navigate({ to: "/vaults/$vaultId", params: { vaultId: vault.id } });
    },
  });
  const errors = form.formState.errors;
  const pickOwner = !userId && users.items.length > 1;
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      {trigger && <DialogTrigger asChild>{trigger}</DialogTrigger>}
      <DialogContent>
        <form
          noValidate
          className="grid gap-4"
          onSubmit={form.handleSubmit((values) => create.mutate(values))}
        >
          <DialogHeader>
            <DialogTitle>{t("vaults.create")}</DialogTitle>
          </DialogHeader>
          <FieldGroup>
            <Field data-invalid={!!errors.name}>
              <FieldLabel htmlFor="vault-name">{t("vaults.name")}</FieldLabel>
              <Input
                id="vault-name"
                autoComplete="off"
                placeholder="Notes"
                aria-invalid={!!errors.name}
                {...form.register("name")}
              />
            </Field>
            {pickOwner && (
              <Field data-invalid={!!errors.userId}>
                <FieldLabel htmlFor="vault-owner">{t("vaults.owner")}</FieldLabel>
                <Controller
                  control={form.control}
                  name="userId"
                  render={({ field }) => (
                    <Select value={field.value} onValueChange={field.onChange}>
                      <SelectTrigger id="vault-owner" aria-invalid={!!errors.userId}>
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        {users.items.map((user) => (
                          <SelectItem key={user.id} value={user.id}>
                            {user.display_name} ({user.name})
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                  )}
                />
              </Field>
            )}
            {noUsers && (
              <Field data-invalid={!!errors.ownerName}>
                <FieldLabel htmlFor="vault-owner-name">{t("vaults.ownerName")}</FieldLabel>
                <Input
                  id="vault-owner-name"
                  autoComplete="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  aria-invalid={!!errors.ownerName}
                  {...form.register("ownerName")}
                />
                <FieldDescription>{t("vaults.ownerNameHelp")}</FieldDescription>
              </Field>
            )}
          </FieldGroup>
          <ErrorAlert error={create.error} />
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" disabled={create.isPending || users.isPending}>
              {t("vaults.create")}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function VaultTable({ vaults, showOwner }: { vaults: Vault[]; showOwner: boolean }) {
  const { t } = useTranslation();
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>{t("vaults.name")}</TableHead>
          {showOwner && <TableHead>{t("vaults.owner")}</TableHead>}
          <TableHead>{t("vaults.state")}</TableHead>
          <TableHead className="text-right">{t("vaults.devices")}</TableHead>
          <TableHead className="text-right">{t("vaults.createdAt")}</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {vaults.map((vault) => (
          <TableRow key={vault.id}>
            <TableCell>
              <Link
                to="/vaults/$vaultId"
                params={{ vaultId: vault.id }}
                className="font-medium hover:underline"
              >
                {vault.name}
              </Link>
            </TableCell>
            {showOwner && (
              <TableCell label={t("vaults.owner")}>
                <Link
                  to="/users/$userId"
                  params={{ userId: vault.user_id }}
                  className="hover:underline"
                >
                  {vault.user_name}
                </Link>
              </TableCell>
            )}
            <TableCell label={t("vaults.state")}>
              <VaultState vault={vault} />
            </TableCell>
            <TableCell label={t("vaults.devices")} className="text-right tabular-nums">
              {vault.devices}
            </TableCell>
            <TableCell label={t("vaults.createdAt")} className="text-right text-muted-foreground">
              {formatRelative(vault.created_at)}
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}

export function VaultsPage({ userId }: { userId: string | undefined }) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const users = useUsersBrief();
  const vaults = useInfiniteQuery(vaultsListQuery(userId));
  const rows = vaults.data?.pages.flatMap((page) => page.items) ?? [];
  const create = (label: string) => (
    <CreateVaultDialog
      trigger={
        <Button>
          <PlusIcon />
          {label}
        </Button>
      }
    />
  );
  return (
    <div className="grid gap-6">
      <PageHeader
        title={t("vaults.title")}
        description={t("vaults.description")}
        actions={create(t("vaults.create"))}
      />
      {!users.single && users.items.length > 0 && (
        <div className="flex items-center gap-2">
          <Select
            value={userId ?? "all"}
            onValueChange={(value) =>
              navigate({
                to: "/vaults",
                search: value === "all" ? {} : { user: value },
              })
            }
          >
            <SelectTrigger className="w-56" aria-label={t("vaults.owner")}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">
                {t("vaults.owner")}: {t("list.all")}
              </SelectItem>
              {users.items.map((user) => (
                <SelectItem key={user.id} value={user.id}>
                  {user.display_name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      )}
      {vaults.isPending ? (
        <Skeleton className="h-40" />
      ) : vaults.isError ? (
        <ErrorAlert error={vaults.error} />
      ) : rows.length === 0 ? (
        <EmptyState message={t("vaults.empty")} action={create(t("vaults.emptyAction"))} />
      ) : (
        <>
          <VaultTable vaults={rows} showOwner={!users.single} />
          <LoadMore {...vaults} />
        </>
      )}
    </div>
  );
}
