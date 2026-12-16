import { type ReactNode, useState } from "react";
import { useTranslation } from "react-i18next";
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
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";

/**
 * For irreversible actions with a large impact (docs/06 §1.5): the name
 * must be typed, and the password is asked again when the server wants it.
 */
export function DangerDialog({
  trigger,
  title,
  description,
  details,
  confirmName,
  action,
  busy,
  onConfirm,
}: {
  trigger: ReactNode;
  title: string;
  description: string;
  details?: ReactNode;
  confirmName: string;
  action: string;
  busy: boolean;
  /** Resolves when done; the dialog closes on success. */
  onConfirm: () => Promise<unknown>;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [typed, setTyped] = useState("");
  const matches = typed.trim() === confirmName;
  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (!next) setTyped("");
      }}
    >
      <DialogTrigger asChild>{trigger}</DialogTrigger>
      <DialogContent>
        <form
          className="grid gap-4"
          onSubmit={async (event) => {
            event.preventDefault();
            if (!matches) return;
            try {
              await onConfirm();
              setOpen(false);
              setTyped("");
            } catch {
              // Reported by the action; keep the dialog open.
            }
          }}
        >
          <DialogHeader>
            <DialogTitle>{title}</DialogTitle>
            <DialogDescription>{description}</DialogDescription>
          </DialogHeader>
          {details}
          <Field>
            <FieldLabel htmlFor="danger-confirm">
              {t("vaults.typeName", { name: confirmName })}
            </FieldLabel>
            <Input
              id="danger-confirm"
              autoComplete="off"
              spellCheck={false}
              value={typed}
              onChange={(event) => setTyped(event.target.value)}
            />
          </Field>
          <DialogFooter>
            <Button type="button" variant="outline" onClick={() => setOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button type="submit" variant="destructive" disabled={!matches || busy}>
              {action}
            </Button>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  );
}
