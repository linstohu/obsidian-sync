// docs/06 §3.5–3.7: lockouts, alert handling and compaction. Runs after
// console.spec.ts, on the same obsync, whose sync plane trusts 127.0.0.1
// as a proxy so that requests can come "from" other addresses.
import { expect, type Page, test } from "@playwright/test";
import { NEW_PASSWORD, SYNC_URL } from "./server";

test.describe.configure({ mode: "serial" });

let page: Page;
let device: { database: string; username: string; password: string };

/** A LiveSync device's first request, from `ip`. */
const probe = (password: string, ip: string) =>
  fetch(`${SYNC_URL}/${device.database}/`, {
    headers: {
      authorization: `Basic ${Buffer.from(`${device.username}:${password}`).toString("base64")}`,
      "x-forwarded-for": ip,
    },
  }).then((response) => response.status);

test.beforeAll(async ({ browser }) => {
  page = await browser.newPage();
  await page.goto("/login");
  await page.fill("#username", "admin");
  await page.fill("#password", NEW_PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page).toHaveURL(/\/$/);

  await page.goto("/vaults");
  await page.getByRole("button", { name: "New vault" }).first().click();
  await page.fill("#vault-name", "Guarded");
  await page.getByRole("dialog").getByRole("button", { name: "New vault" }).click();
  await expect(page.getByText("Add the first device now?")).toBeVisible({ timeout: 30_000 });
  await page.getByRole("link", { name: "Add device" }).first().click();
  await page.getByRole("button", { name: "Windows" }).click();
  await page.getByRole("button", { name: "Create device" }).click();
  await expect(page.getByRole("img", { name: "Scan on the device" })).toBeVisible();
  const [, database, username, password] = await page.locator("code").allInnerTexts();
  device = { database: database ?? "", username: username ?? "", password: password ?? "" };
});

test.afterAll(async () => {
  await page.close();
});

test("wrong tokens lock the device out until an administrator lifts it", async () => {
  expect(await probe(device.password, "198.51.100.1")).toBe(200);
  for (let attempt = 0; attempt < 5; attempt++) {
    expect(await probe("obs_wrong", "198.51.100.1")).toBe(401);
  }
  // Even the right token is refused from there now; elsewhere it works.
  expect(await probe(device.password, "198.51.100.1")).toBe(401);
  expect(await probe(device.password, "198.51.100.9")).toBe(200);

  await page.goto("/devices");
  const row = page.getByRole("row").filter({ hasText: device.username });
  await expect(row).toContainText(/Locked · \d+ min left/);
  await expect(row).toContainText("wrong token from 198.51.100.1");

  await page.goto("/security");
  const lockouts = page.getByRole("listitem").filter({ hasText: device.username });
  await expect(lockouts).toContainText(/Locked · \d+ min left/);
  await lockouts.getByRole("button", { name: "Lift lockout" }).click();
  await expect(page.getByText("Nothing is locked out.")).toBeVisible();
  expect(await probe(device.password, "198.51.100.1")).toBe(200);
});

test("failures from several addresses raise a leak alert that rotation resolves", async () => {
  // One more address on top of 198.51.100.1 above makes three.
  expect(await probe("obs_wrong", "203.0.113.7")).toBe(401);
  expect(await probe("obs_wrong", "2001:db8::7")).toBe(401);

  await page.goto("/security");
  const alert = page
    .getByRole("listitem")
    .filter({ hasText: "A device token may have leaked" })
    .filter({ hasText: "Windows" });
  await expect(alert).toBeVisible();
  await alert.getByRole("button", { name: "Acknowledge" }).click();
  await expect(alert).toBeHidden();
  await page.getByRole("radio", { name: "All" }).click();
  await expect(alert).toContainText("acknowledged");

  // Acknowledged is not resolved: the device stays flagged.
  await page.goto("/devices");
  await expect(page.getByRole("row").filter({ hasText: device.username })).toContainText(
    "Token may have leaked",
  );
  await page.getByRole("link", { name: "Windows", exact: true }).click();
  await expect(page.getByText("This device's token may have leaked")).toBeVisible();
  await page
    .getByRole("alert")
    .filter({ hasText: "This device's token may have leaked" })
    .getByRole("button", { name: "Rotate token" })
    .click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Rotate token" }).click();
  await expect(page.getByRole("img", { name: "Scan on the device" })).toBeVisible();
  const password = (await page.locator("code").allInnerTexts())[3] ?? "";
  expect(password).toMatch(/^obs_/);
  expect(password).not.toBe(device.password);
  expect(await probe(device.password, "198.51.100.1")).toBe(401);
  device.password = password;
  expect(await probe(device.password, "198.51.100.1")).toBe(200);

  await page.goto("/security");
  await page.getByRole("radio", { name: "All" }).click();
  await expect(alert).toContainText("resolved");
  await page.goto("/devices");
  await expect(page.getByRole("row").filter({ hasText: device.username })).not.toContainText(
    "Token may have leaked",
  );
});

test("compaction reports the sizes before and after", async () => {
  await page.goto("/vaults");
  await page.getByRole("link", { name: "Guarded", exact: true }).click();
  await page.getByRole("button", { name: "Compact" }).click();
  await expect(page.getByText("Compaction started.")).toBeVisible();
  await expect(page.getByText(/Last compacted .+: .+ → .+\./)).toBeVisible({ timeout: 30_000 });
  await expect(page.getByRole("button", { name: "Compact" })).toBeEnabled();
});

test("rotating the storage account does not interrupt devices", async () => {
  await page.getByRole("button", { name: "Advanced" }).click();
  const accounts = page.getByRole("listitem").filter({ hasText: /^sa_/ });
  await expect(accounts).toHaveCount(1);
  // Keep syncing throughout, as a device would.
  let syncing = true;
  const statuses: number[] = [];
  const traffic = (async () => {
    while (syncing) {
      statuses.push(await probe(device.password, "198.51.100.1"));
      // About 10 requests a second, under the per-device rate limit.
      await new Promise((done) => setTimeout(done, 100));
    }
  })();
  await page.getByRole("button", { name: "Rotate" }).click();
  await expect(page.getByText("Rotation started.", { exact: false })).toBeVisible();
  await expect(page.getByText(/Replaced; removed at/)).toBeVisible({ timeout: 30_000 });
  await expect(accounts.filter({ hasText: "In use" })).toContainText("1 device");
  syncing = false;
  await traffic;
  expect(statuses.length).toBeGreaterThan(0);
  expect(statuses.filter((status) => status !== 200)).toEqual([]);
});

test("the audit timeline records lockouts, rotation and compaction", async () => {
  await page.goto("/audit");
  for (const text of [
    "Lockout lifted",
    "Address locked out",
    "Device token rotated",
    "Vault compacted",
    "Storage account rotated",
  ]) {
    await expect(page.getByText(text).first()).toBeVisible();
  }
});
