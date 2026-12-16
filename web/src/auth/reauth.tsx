import { useQueryClient } from "@tanstack/react-query";
import {
  createContext,
  type FormEvent,
  type ReactNode,
  useCallback,
  useContext,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { ApiError, api, call } from "@/api/client";
import { ErrorAlert } from "@/components/error-alert";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { meQuery } from "./session";

/** Thrown when the administrator closes the password prompt. */
export class ReauthCancelled extends Error {
  constructor() {
    super("re-authentication cancelled");
    this.name = "ReauthCancelled";
  }
}

type Run = <T>(action: () => Promise<T>) => Promise<T>;
const ReauthContext = createContext<Run | null>(null);

/**
 * Returns a wrapper for sensitive actions: when the server answers
 * `reauth_required`, it asks for the password and runs the action again.
 */
export function useReauth(): Run {
  const run = useContext(ReauthContext);
  if (!run) throw new Error("useReauth outside ReauthProvider");
  return run;
}

export function ReauthProvider({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const [open, setOpen] = useState(false);
  const [password, setPassword] = useState("");
  const [error, setError] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const settle = useRef<((confirmed: boolean) => void) | null>(null);

  const ask = useCallback(
    () =>
      new Promise<boolean>((resolve) => {
        settle.current = resolve;
        setPassword("");
        setError(null);
        setOpen(true);
      }),
    [],
  );

  const finish = (confirmed: boolean) => {
    setOpen(false);
    settle.current?.(confirmed);
    settle.current = null;
  };

  const run: Run = useCallback(
    async (action) => {
      try {
        return await action();
      } catch (error) {
        if (!(error instanceof ApiError) || error.code !== "reauth_required") throw error;
        if (!(await ask())) throw new ReauthCancelled();
        return await action();
      }
    },
    [ask],
  );

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const me = await call(api.POST("/api/auth/reauth", { body: { password } }));
      queryClient.setQueryData(meQuery.queryKey, me);
      finish(true);
    } catch (error) {
      setError(error);
    } finally {
      setBusy(false);
    }
  };

  return (
    <ReauthContext.Provider value={run}>
      {children}
      <Dialog open={open} onOpenChange={(next) => !next && finish(false)}>
        <DialogContent className="sm:max-w-sm">
          <form onSubmit={submit} className="grid gap-4">
            <DialogHeader>
              <DialogTitle>{t("reauth.title")}</DialogTitle>
              <DialogDescription>{t("reauth.body")}</DialogDescription>
            </DialogHeader>
            <FieldGroup>
              <Field>
                <FieldLabel htmlFor="reauth-password">{t("auth.password")}</FieldLabel>
                <Input
                  id="reauth-password"
                  type="password"
                  autoComplete="current-password"
                  autoFocus
                  required
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                />
              </Field>
            </FieldGroup>
            <ErrorAlert error={error} />
            <DialogFooter>
              <Button type="button" variant="outline" onClick={() => finish(false)}>
                {t("common.cancel")}
              </Button>
              <Button type="submit" disabled={busy || password === ""}>
                {t("reauth.submit")}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </ReauthContext.Provider>
  );
}
