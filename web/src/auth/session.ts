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

export function loadMe(queryClient: QueryClient): Promise<Me | null> {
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
