// The key flows of docs/06 §3, in order, as one administrator would do them.
import { expect, type Page, test } from "@playwright/test";
import { REAUTH_WINDOW_MS, SYNC_URL } from "./server";

const NEW_PASSWORD = "e2e correct horse battery staple";

test.describe.configure({ mode: "serial" });

let page: Page;
const problems: string[] = [];
/** The connection of the device added in "add a device". */
let connection: { database: string; username: string; password: string };

const basic = (username: string, password: string) =>
  `Basic ${Buffer.from(`${username}:${password}`).toString("base64")}`;

/** What a LiveSync device does first: read the database. */
const syncProbe = (username: string, password: string) =>
  fetch(`${SYNC_URL}/${connection.database}/`, {
    headers: { authorization: basic(username, password) },
  }).then((response) => response.status);

test.beforeAll(async ({ browser }) => {
  page = await browser.newPage();
  page.on("pageerror", (error) => problems.push(String(error)));
  page.on("console", (message) => {
    // The CSP must not block anything the console does.
    if (message.type() === "error" && /Content Security Policy/i.test(message.text())) {
      problems.push(message.text());
    }
  });
});

test.afterAll(async () => {
  expect(problems).toEqual([]);
  await page.close();
});

test("3.1 first sign-in asks for a new password, then shows the checklist", async () => {
  await page.goto("/");
  await expect(page).toHaveURL(/\/login/);
  await page.fill("#username", "admin");
  await page.fill("#password", "not the password");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText("Wrong username or password.")).toBeVisible();

  await page.fill("#password", process.env.E2E_ADMIN_PASSWORD ?? "");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Set your own password" })).toBeVisible();
  await page.fill("#current-password", process.env.E2E_ADMIN_PASSWORD ?? "");
  await page.fill("#new-password", NEW_PASSWORD);
  await page.fill("#repeat-password", NEW_PASSWORD);
  await page.getByRole("button", { name: "Change password" }).click();

  await expect(page.getByText("Getting started")).toBeVisible();
  await expect(page.getByText("Create your first vault")).toBeVisible();
  // The test server's sync address is plain HTTP, which the check points out.
  await expect(page.getByText("The sync address is not HTTPS", { exact: false })).toBeVisible();
  await expect(page.getByText("0 of 4 done")).toBeVisible();
});

test("3.2 creating the first vault creates its owner and becomes ready", async () => {
  await page.getByRole("link", { name: "Vaults", exact: true }).click();
  await page.getByRole("button", { name: "New vault" }).first().click();
  await page.fill("#vault-name", "Notes");
  await page.fill("#vault-owner-name", "e2e");
  await page.getByRole("dialog").getByRole("button", { name: "New vault" }).click();
  // The new vault's page opens; "ready" arrives through the event stream.
  await expect(page.getByRole("heading", { name: "Notes" })).toBeVisible();
  await expect(page.getByText("Add the first device now?")).toBeVisible({ timeout: 30_000 });
});

test("3.3 adding a device shows the connection once and sees it connect", async () => {
  await page.getByRole("link", { name: "Add device" }).first().click();
  await expect(page.getByRole("combobox", { name: "Vault" })).toContainText("Notes");
  await page.getByRole("button", { name: "iPhone" }).click();
  await expect(page.locator("#device-name")).toHaveValue("iPhone");
  await page.getByRole("button", { name: "Create device" }).click();

  await expect(
    page.getByText("The token is shown only this once.", { exact: false }),
  ).toBeVisible();
  const [serverUrl, database, username, password] = await page.locator("code").allInnerTexts();
  expect(serverUrl).toBe(SYNC_URL);
  connection = { database: database ?? "", username: username ?? "", password: password ?? "" };
  const link = await page.getByRole("link", { name: /Open in Obsidian/ }).getAttribute("href");
  expect(link).toMatch(/^obsidian:\/\/setuplivesync\?settingsQR=/);
  await expect(page.getByRole("img", { name: "Scan on the device" })).toBeVisible();

  await page.getByRole("button", { name: "Next: wait for the device" }).click();
  await expect(page.getByText("Waiting for the device to connect…")).toBeVisible();
  expect(await syncProbe(connection.username, connection.password)).toBe(200);
  await expect(page.getByText(/Connected · from 127\.0\.0\.1/)).toBeVisible();

  await page.getByRole("link", { name: "Done" }).click();
  await expect(page.getByRole("heading", { name: "iPhone" })).toBeVisible();
  await expect(page.getByText("Online", { exact: true })).toBeVisible();
});

test("3.4 rotating the token stops the old one at once", async () => {
  await page.getByRole("button", { name: "Rotate token" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Rotate token" }).click();
  await expect(
    page.getByText("The token is shown only this once.", { exact: false }),
  ).toBeVisible();
  const fresh = (await page.locator("code").allInnerTexts())[3] ?? "";
  expect(fresh).not.toBe(connection.password);
  expect(await syncProbe(connection.username, connection.password)).toBe(401);
  expect(await syncProbe(connection.username, fresh)).toBe(200);
  connection.password = fresh;
  await page.getByRole("button", { name: "Done" }).click();
});

test("a disabled device is refused until undone", async () => {
  await page.getByRole("button", { name: "Disable device" }).click();
  await expect(page.getByRole("button", { name: "Enable device" })).toBeVisible();
  expect(await syncProbe(connection.username, connection.password)).toBe(401);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("button", { name: "Disable device" })).toBeVisible();
  expect(await syncProbe(connection.username, connection.password)).toBe(200);
});

test("3.6 deleting a vault needs its name and the password again", async () => {
  await page.getByRole("link", { name: "Notes" }).first().click();
  await page.waitForTimeout(REAUTH_WINDOW_MS + 500);
  await page.getByRole("button", { name: "Delete vault" }).click();
  await page.locator("#danger-confirm").fill("Notes");
  await page.getByRole("dialog").getByRole("button", { name: "Delete vault" }).click();
  await expect(page.getByRole("heading", { name: "Confirm it's you" })).toBeVisible();
  await page.fill("#reauth-password", NEW_PASSWORD);
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/vaults$/);
});

test("the audit timeline records what happened", async () => {
  await page.getByRole("link", { name: "Audit" }).click();
  await expect(page.getByText("Vault Notes created")).toBeVisible();
  await expect(page.getByText("Device iPhone added")).toBeVisible();
  await expect(page.getByText("Device token rotated")).toBeVisible();
  await expect(page.getByText("Deletion of vault Notes requested")).toBeVisible();
});
