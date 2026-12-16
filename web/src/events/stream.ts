import type { QueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useSyncExternalStore } from "react";

/** Event names sent by `GET /api/events` (docs/05-admin-plane.md §5). */
export const EVENT_KINDS = [
  "vault.updated",
  "device.connected",
  "device.presence",
  "alert.raised",
  "alert.resolved",
  "lockout.changed",
  "breaker.changed",
  "health.changed",
] as const;
export type EventKind = (typeof EVENT_KINDS)[number];
export type AdminEvent = { kind: EventKind; data: Record<string, unknown> };

/** Query key prefixes each event makes stale. */
const STALE: Record<EventKind, string[]> = {
  "vault.updated": ["vaults", "users", "overview", "audit"],
  "device.connected": ["devices", "vaults", "overview", "audit"],
  "device.presence": ["devices", "overview"],
  "alert.raised": ["alerts", "overview"],
  "alert.resolved": ["alerts", "overview"],
  "lockout.changed": ["lockouts", "audit"],
  "breaker.changed": ["overview", "system"],
  "health.changed": ["overview", "system"],
};

export type StreamStatus = "connecting" | "live" | "reconnecting";

const listeners = new Set<(event: AdminEvent) => void>();
const statusListeners = new Set<() => void>();
let status: StreamStatus = "connecting";

function setStatus(next: StreamStatus) {
  if (next === status) return;
  status = next;
  for (const listener of statusListeners) listener();
}

/** Batches invalidations so a burst of events refetches each list once. */
function invalidator(queryClient: QueryClient) {
  const pending = new Set<string>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  return (prefixes: string[] | "all") => {
    if (prefixes === "all") {
      void queryClient.invalidateQueries();
      return;
    }
    for (const prefix of prefixes) pending.add(prefix);
    if (timer !== undefined) return;
    timer = setTimeout(() => {
      timer = undefined;
      for (const prefix of pending) void queryClient.invalidateQueries({ queryKey: [prefix] });
      pending.clear();
    }, 250);
  };
}

const RETRY_MS = 5_000;

/**
 * Keeps one event stream open while signed in. `onClosed` is called when
 * the server refuses the stream (usually: the session ended); it decides
 * whether to try again.
 */
export function startEventStream(
  queryClient: QueryClient,
  onClosed: () => Promise<boolean>,
): () => void {
  const invalidate = invalidator(queryClient);
  let source: EventSource | null = null;
  let retry: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  let connectedBefore = false;

  const open = () => {
    if (stopped) return;
    source = new EventSource("/api/events");
    source.onopen = () => {
      // After a gap the browser replays what it can; a fresh EventSource
      // cannot, so refresh everything once.
      if (connectedBefore && status !== "live") invalidate("all");
      connectedBefore = true;
      setStatus("live");
    };
    source.addEventListener("resync", () => invalidate("all"));
    for (const kind of EVENT_KINDS) {
      source.addEventListener(kind, (message) => {
        let data: Record<string, unknown> = {};
        try {
          data = JSON.parse((message as MessageEvent<string>).data);
        } catch {
          // Keep going; the invalidation below is what matters.
        }
        invalidate(STALE[kind]);
        for (const listener of listeners) listener({ kind, data });
      });
    }
    source.onerror = () => {
      setStatus("reconnecting");
      // CONNECTING: the browser retries by itself. CLOSED: it gave up,
      // which happens when the server answered with an error status.
      if (source?.readyState !== EventSource.CLOSED) return;
      source = null;
      void onClosed().then((again) => {
        if (again && !stopped) retry = setTimeout(open, RETRY_MS);
      });
    };
  };

  open();
  return () => {
    stopped = true;
    clearTimeout(retry);
    source?.close();
    setStatus("connecting");
  };
}

export function useStreamStatus(): StreamStatus {
  return useSyncExternalStore(
    (listener) => {
      statusListeners.add(listener);
      return () => statusListeners.delete(listener);
    },
    () => status,
  );
}

/** Calls `handler` for every event of `kind` while mounted. */
export function useAdminEvent(kind: EventKind, handler: (data: Record<string, unknown>) => void) {
  const latest = useRef(handler);
  latest.current = handler;
  useEffect(() => {
    const listener = (event: AdminEvent) => {
      if (event.kind === kind) latest.current(event.data);
    };
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }, [kind]);
}
