import { type QueryKey, useMutation, useQueryClient } from "@tanstack/react-query";
import { toast } from "sonner";
import { ReauthCancelled, useReauth } from "@/auth/reauth";
import { errorMessage } from "@/i18n";

/**
 * A mutation that asks for the password when the server wants it, shows
 * failures as toasts (unless `quiet`) and refreshes `invalidates` after
 * success. With `leaves`, `onSuccess` navigates away and runs before the
 * refresh, so the page of a deleted item does not fetch it again.
 */
export function useAction<TInput, TResult>({
  run,
  invalidates = [],
  onSuccess,
  quiet = false,
  leaves = false,
}: {
  run: (input: TInput) => Promise<TResult>;
  invalidates?: QueryKey[];
  onSuccess?: (result: TResult, input: TInput) => void | Promise<void>;
  quiet?: boolean;
  leaves?: boolean;
}) {
  const queryClient = useQueryClient();
  const reauth = useReauth();
  return useMutation({
    mutationFn: (input: TInput) => reauth(() => run(input)),
    onSuccess: async (result, input) => {
      const refresh = () =>
        Promise.all(invalidates.map((queryKey) => queryClient.invalidateQueries({ queryKey })));
      if (leaves) {
        await onSuccess?.(result, input);
        await refresh();
      } else {
        await refresh();
        await onSuccess?.(result, input);
      }
    },
    onError: (error) => {
      if (!quiet && !(error instanceof ReauthCancelled)) toast.error(errorMessage(error));
    },
  });
}
