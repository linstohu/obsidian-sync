import { infiniteQueryOptions, queryOptions } from "@tanstack/react-query";
import { api, call } from "./client";

// Query keys start with the resource name: the event stream invalidates by
// that prefix (src/events/stream.ts).

// Becoming ready emits no event: poll until it happens (docs/02 §4.5).
const NOT_READY_POLL_MS = 5_000;

export const overviewQuery = queryOptions({
  queryKey: ["overview"],
  queryFn: () => call(api.GET("/api/overview")),
  refetchInterval: (query) => (query.state.data?.health.not_ready ? NOT_READY_POLL_MS : false),
});

export const systemQuery = queryOptions({
  queryKey: ["system"],
  queryFn: () => call(api.GET("/api/system")),
  staleTime: 5 * 60_000,
  refetchInterval: (query) => (query.state.data?.not_ready ? NOT_READY_POLL_MS : false),
});

export const openAlertsQuery = queryOptions({
  queryKey: ["alerts", { open: true, acked: false }],
  queryFn: () =>
    call(api.GET("/api/alerts", { params: { query: { open: true, acked: false, limit: 20 } } })),
});

export const recentAuditQuery = queryOptions({
  queryKey: ["audit", { recent: true }],
  queryFn: () => call(api.GET("/api/audit", { params: { query: { limit: 8 } } })),
});

const PAGE = 50;

/** Cursor paging: `pageParam` is the server's `next_cursor`. */
const nextCursor = (page: { next_cursor?: string | null }) => page.next_cursor ?? undefined;

export const usersListQuery = infiniteQueryOptions({
  queryKey: ["users", "list"],
  queryFn: ({ pageParam }) =>
    call(api.GET("/api/users", { params: { query: { limit: PAGE, cursor: pageParam } } })),
  initialPageParam: undefined as string | undefined,
  getNextPageParam: nextCursor,
});

/**
 * The first users, for owner pickers and to tell whether there is only one
 * user (the console then hides the user level, docs/06 §2).
 */
export const usersBriefQuery = queryOptions({
  queryKey: ["users", "brief"],
  queryFn: () => call(api.GET("/api/users", { params: { query: { limit: 200 } } })),
});

export const userQuery = (id: string) =>
  queryOptions({
    queryKey: ["users", "one", id],
    queryFn: () => call(api.GET("/api/users/{id}", { params: { path: { id } } })),
  });

export const vaultsListQuery = (userId?: string) =>
  infiniteQueryOptions({
    queryKey: ["vaults", "list", { userId }],
    queryFn: ({ pageParam }) =>
      call(
        api.GET("/api/vaults", {
          params: { query: { limit: PAGE, cursor: pageParam, user_id: userId } },
        }),
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: nextCursor,
  });

export const vaultQuery = (id: string) =>
  queryOptions({
    queryKey: ["vaults", "one", id],
    queryFn: () => call(api.GET("/api/vaults/{id}", { params: { path: { id } } })),
    // Follow a compaction until CouchDB reports it done.
    refetchInterval: (query) => (query.state.data?.stats?.compact_running ? 3_000 : false),
  });

export const storageAccountsQuery = (id: string) =>
  queryOptions({
    queryKey: ["vaults", "accounts", id],
    queryFn: () => call(api.GET("/api/vaults/{id}/storage-accounts", { params: { path: { id } } })),
    // Follow a rotation until it settles.
    refetchInterval: (query) =>
      query.state.data?.some((account) => account.state !== "active") ? 3_000 : false,
  });

export type DeviceFilter = {
  vaultId?: string | undefined;
  userId?: string | undefined;
  status?: "active" | "disabled" | undefined;
  online?: boolean | undefined;
};

export const devicesListQuery = (filter: DeviceFilter) =>
  infiniteQueryOptions({
    queryKey: ["devices", "list", filter],
    queryFn: ({ pageParam }) =>
      call(
        api.GET("/api/devices", {
          params: {
            query: {
              limit: PAGE,
              cursor: pageParam,
              vault_id: filter.vaultId,
              user_id: filter.userId,
              status: filter.status,
              online: filter.online,
            },
          },
        }),
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: nextCursor,
  });

export type AuditFilter = {
  /** An action prefix ending in `.`, e.g. `vault.`. */
  category?: string | undefined;
  actor?: string | undefined;
  /** Milliseconds back from now. */
  span?: number | undefined;
  targetKind?: string | undefined;
  targetId?: string | undefined;
};

export const auditListQuery = (filter: AuditFilter) =>
  infiniteQueryOptions({
    queryKey: ["audit", "list", filter],
    queryFn: ({ pageParam }) =>
      call(
        api.GET("/api/audit", {
          params: {
            query: {
              limit: PAGE,
              cursor: pageParam,
              action: filter.category,
              actor_kind: filter.actor,
              from: filter.span === undefined ? undefined : Date.now() - filter.span,
              target_kind: filter.targetKind,
              target_id: filter.targetId,
            },
          },
        }),
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: nextCursor,
  });

export const adminsQuery = queryOptions({
  queryKey: ["admins"],
  queryFn: () => call(api.GET("/api/admins")),
});

/** Lockouts in force (docs/05 §4.6); `lockout.changed` refreshes them. */
export const lockoutsQuery = queryOptions({
  queryKey: ["lockouts"],
  queryFn: () => call(api.GET("/api/security/lockouts")),
});

/** Unresolved alerts, acknowledged or not: devices are flagged from these. */
export const unresolvedAlertsQuery = queryOptions({
  queryKey: ["alerts", { open: true }],
  queryFn: () => call(api.GET("/api/alerts", { params: { query: { open: true, limit: 200 } } })),
});

export const alertsListQuery = (view: "attention" | "all") =>
  infiniteQueryOptions({
    queryKey: ["alerts", "list", view],
    queryFn: ({ pageParam }) =>
      call(
        api.GET("/api/alerts", {
          params: {
            query: {
              limit: PAGE,
              cursor: pageParam,
              ...(view === "attention" ? { open: true, acked: false } : {}),
            },
          },
        }),
      ),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: nextCursor,
  });

/** The latest administrator sign-ins, failures and sign-outs. */
export const signInsQuery = queryOptions({
  queryKey: ["audit", { signIns: true }],
  queryFn: () =>
    call(api.GET("/api/audit", { params: { query: { action: "auth.admin.", limit: 15 } } })),
});

/** The vault's most recent compaction, for the before/after sizes. */
export const lastCompactionQuery = (vaultId: string) =>
  queryOptions({
    queryKey: ["audit", { compaction: vaultId }],
    queryFn: () =>
      call(
        api.GET("/api/audit", {
          params: {
            query: {
              action: "vault.compacted",
              target_kind: "vault",
              target_id: vaultId,
              limit: 1,
            },
          },
        }),
      ),
  });
