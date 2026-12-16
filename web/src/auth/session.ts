import { type QueryClient, queryOptions } from "@tanstack/react-query";
import { ApiError, api, call, type Schemas } from "@/api/client";

export type Me = Schemas["Me"];

/** The signed-in administrator, or `null` without a valid session. */
export const meQuery = queryOptions({
  queryKey: ["me"],
  queryFn: async (): Promise<Me | null> => {
    try {
      return await call(api.GET("/api/auth/me"));
    } catch (error) {
      if (error instanceof ApiError && error.code === "unauthenticated") return null;
      throw error;
    }
  },
  staleTime: 60_000,
});

/**
 * The session for route guards. Cached, except after an invalidation:
 * `ensureQueryData` would still hand out the old value, e.g. one that says
 * the password must be changed right after it was.
 */
export function loadMe(queryClient: QueryClient): Promise<Me | null> {
  if (queryClient.getQueryState(meQuery.queryKey)?.isInvalidated) {
    return queryClient.fetchQuery(meQuery);
  }
  return queryClient.ensureQueryData(meQuery);
}

export async function logout(queryClient: QueryClient) {
  try {
    await call(api.POST("/api/auth/logout"));
  } finally {
    queryClient.clear();
    queryClient.setQueryData(meQuery.queryKey, null);
  }
}
