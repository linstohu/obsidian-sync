import { defineConfig } from "@playwright/test";
import { ADMIN_URL } from "./e2e/server";

// Browser tests of the console against a real obsync and CouchDB:
//   OBSYNC_TEST_COUCHDB_URL=http://admin:devpass@127.0.0.1:15984 pnpm e2e
// The flows share one obsync with an empty control store and run in order.
export default defineConfig({
  testDir: "e2e",
  globalSetup: "./e2e/server.ts",
  fullyParallel: false,
  workers: 1,
  timeout: 60_000,
  expect: { timeout: 15_000 },
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  use: {
    baseURL: ADMIN_URL,
    locale: "en-US",
    timezoneId: "UTC",
    trace: "retain-on-failure",
  },
  projects: [{ name: "chromium", use: { browserName: "chromium" } }],
});
