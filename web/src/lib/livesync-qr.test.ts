import { decodeAnyArray, encodeAnyArray as reference } from "octagonal-wheels/object";
import { describe, expect, it } from "vitest";
import { encodeAnyArray, liveSyncQrLink } from "./livesync-qr";

const connection = {
  server_url: "https://sync.example.com",
  database: "v_01a27ca2122b76d59fc792f3135e3c3a",
  username: "alice-iphone",
  password: "tok_ABC-def_123",
};

describe("LiveSync QR link", () => {
  it("matches the plugin's own encoder", () => {
    const samples = [
      ["", undefined, "https://x", "u", "p", "d"],
      ["密码", "x".repeat(40), "y".repeat(2000)],
    ];
    for (const sample of samples) expect(encodeAnyArray(sample)).toBe(reference(sample));
  });

  it("decodes, with the plugin's decoder, to the connection at LiveSync's positions", () => {
    const link = liveSyncQrLink(connection);
    const prefix = "obsidian://setuplivesync?settingsQR=";
    expect(link.startsWith(prefix)).toBe(true);
    const decoded = decodeAnyArray(decodeURIComponent(link.slice(prefix.length)));
    expect(decoded).toEqual([
      "",
      undefined,
      connection.server_url,
      connection.username,
      connection.password,
      connection.database,
    ]);
  });
});
