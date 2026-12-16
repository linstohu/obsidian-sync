import { QueryClient } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "@/api/client";
import { loadMe, meQuery } from "./session";

const me = (mustChange: boolean) => ({
  id: "a1",
  username: "admin",
  must_change_password: mustChange,
  session: { id: "s1", created_at: 0, last_seen_at: 0, expires_at: 0, reauth_until: null },
});

afterEach(() => vi.restoreAllMocks());

describe("loadMe", () => {
  it("fetches again after an invalidation instead of returning the old value", async () => {
    const queryClient = new QueryClient();
    queryClient.setQueryData(meQuery.queryKey, me(true) as never);
    const fetchMock = vi
      .spyOn(api, "GET")
      .mockResolvedValue({ data: me(false), response: new Response() } as never);

    expect((await loadMe(queryClient))?.must_change_password).toBe(true);
    expect(fetchMock).not.toHaveBeenCalled();

    await queryClient.invalidateQueries({ queryKey: meQuery.queryKey });
    expect((await loadMe(queryClient))?.must_change_password).toBe(false);
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });
});
