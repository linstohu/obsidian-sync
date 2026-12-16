import createClient, { type Middleware } from "openapi-fetch";
import type { components, paths } from "./schema";

export type Schemas = components["schemas"];

/** An error response from the admin API, or a network failure. */
export class ApiError extends Error {
  readonly status: number;
  /** Stable code to localise; `network` when the server was not reached. */
  readonly code: string;
  readonly details: Record<string, unknown>;
  /** Seconds, from `Retry-After`. */
  readonly retryAfter: number | undefined;

  constructor(
    status: number,
    code: string,
    message: string,
    details: Record<string, unknown> = {},
    retryAfter?: number,
  ) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.details = details;
    this.retryAfter = retryAfter;
  }
}

type Listener = (error: ApiError) => void;
const listeners = new Set<Listener>();

/**
 * Called for responses that affect the whole console: `unauthenticated`
 * (back to the login page) and `password_change_required`.
 */
export function onSessionError(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

const SESSION_CODES = new Set(["unauthenticated", "password_change_required"]);
const SELF_HANDLED = new Set(["/api/auth/login", "/api/auth/me"]);

async function toApiError(response: Response): Promise<ApiError> {
  const retry = Number(response.headers.get("retry-after"));
  const retryAfter = Number.isFinite(retry) && retry > 0 ? retry : undefined;
  try {
    const body = (await response.clone().json()) as Partial<Schemas["ErrorBody"]>;
    const error = body.error;
    if (error && typeof error.code === "string") {
      const details =
        error.details && typeof error.details === "object"
          ? (error.details as Record<string, unknown>)
          : {};
      return new ApiError(response.status, error.code, error.message ?? "", details, retryAfter);
    }
  } catch {
    // Not JSON: a proxy in between, most likely.
  }
  return new ApiError(response.status, "http_error", response.statusText, {}, retryAfter);
}

const errors: Middleware = {
  async onResponse({ response, request }) {
    if (response.ok) return undefined;
    const error = await toApiError(response);
    // The login form and the session check handle their own failures.
    const path = new URL(request.url).pathname;
    if (SESSION_CODES.has(error.code) && !SELF_HANDLED.has(path)) {
      for (const listener of listeners) listener(error);
    }
    throw error;
  },
  onError({ error }) {
    if (error instanceof ApiError) return error;
    return new ApiError(0, "network", error instanceof Error ? error.message : String(error));
  },
};

/** Same-origin client: the session cookie is sent automatically. */
export const api = createClient<paths>({ baseUrl: window.location.origin });
api.use(errors);

/**
 * Unwraps an openapi-fetch result. Errors are thrown by the middleware, so
 * a missing `data` only happens for bodiless responses such as 204.
 */
export async function call<T>(request: Promise<{ data?: T; error?: unknown }>): Promise<T> {
  const { data, error } = await request;
  if (error !== undefined) throw error;
  return data as T;
}
