import { QueryClient } from "@tanstack/react-query";
import { ApiError } from "@/api/client";

/** Errors that retrying will not fix. */
function permanent(error: unknown): boolean {
  return error instanceof ApiError && error.status >= 400 && error.status < 500;
}

export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      // The event stream keeps the cache fresh; no polling on focus.
      refetchOnWindowFocus: false,
      staleTime: 30_000,
      retry: (count, error) => !permanent(error) && count < 2,
    },
    mutations: { retry: false },
  },
});
