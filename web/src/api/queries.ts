import { queryOptions } from "@tanstack/react-query";
import { api, call } from "./client";

// Query keys start with the resource name: the event stream invalidates by
// that prefix (src/events/stream.ts).

export const overviewQuery = queryOptions({
  queryKey: ["overview"],
  queryFn: () => call(api.GET("/api/overview")),
});

export const systemQuery = queryOptions({
  queryKey: ["system"],
  queryFn: () => call(api.GET("/api/system")),
  staleTime: 5 * 60_000,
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
