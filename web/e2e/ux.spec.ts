// docs/06 §1.7–1.8: command palette, dark mode, narrow screens and
// WCAG 2.2 AA. Runs after console.spec.ts, on the same obsync.
import AxeBuilder from "@axe-core/playwright";
import { expect, type Page, test } from "@playwright/test";
import { NEW_PASSWORD } from "./server";

test.describe.configure({ mode: "serial" });

let page: Page;
/** Detail pages made along the way, also checked for WCAG. */
const details: string[] = [];

const PAGES = [
  "/",
  "/users",
  "/vaults",
  "/devices",
  "/devices/new",
  "/security",
  "/audit",
  "/settings/account",
  "/settings/admins",
  "/settings/system",
];

async function signIn(target: Page) {
  await target.goto("/login");
  await target.fill("#username", "admin");
  await target.fill("#password", NEW_PASSWORD);
  await target.getByRole("button", { name: "Sign in" }).click();
  await expect(target).toHaveURL(/\/$/);
}

/** WCAG 2.0–2.2 A and AA violations on the current page, by rule and element. */
async function violations(target: Page): Promise<string[]> {
  // Half-faded toasts and dialogs would be measured at partial opacity.
  await target.waitForFunction(() =>
    document.getAnimations().every((animation) => animation.playState !== "running"),
  );
  const result = await new AxeBuilder({ page: target })
    .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"])
    .analyze();
  return result.violations.flatMap((violation) =>
    violation.nodes.map(
      (node) =>
        `${violation.id}: ${node.target.join(" ")} (${node.any[0]?.message ?? node.failureSummary})`,
    ),
  );
}

async function settle(target: Page, path: string) {
  await target.goto(path);
  await expect(target.getByRole("heading", { level: 1 }).first()).toBeVisible();
  // Let queries land and animations finish.
  await target.waitForTimeout(400);
}

test.beforeAll(async ({ browser }) => {
  // axe needs pages from an explicit context.
  page = await (await browser.newContext()).newPage();
  await signIn(page);
});

test.afterAll(async () => {
  await page.context().close();
});

test("the command palette goes anywhere and runs actions", async () => {
  await page.keyboard.press("Control+K");
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await expect(palette).toBeVisible();
  await page.keyboard.type("securi");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/security$/);
  await expect(palette).toBeHidden();

  await page.keyboard.press("Control+K");
  await page.keyboard.type("new vault");
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "New vault" });
  await expect(dialog).toBeVisible();
  await dialog.locator("#vault-name").fill("Palette");
  await dialog.getByRole("button", { name: "New vault" }).click();
  await expect(page.getByRole("heading", { name: "Palette", level: 1 })).toBeVisible();
  await expect(page.getByText("Add the first device now?")).toBeVisible({ timeout: 30_000 });
  details.push(new URL(page.url()).pathname);

  // A device too, for the connection step and the device page.
  await page.getByRole("link", { name: "Add device" }).first().click();
  await page.getByRole("button", { name: "Mac" }).click();
  await page.getByRole("button", { name: "Create device" }).click();
  await expect(page.getByRole("img", { name: "Scan on the device" })).toBeVisible();
  // The connection step exists only once; check it now.
  expect(await violations(page)).toEqual([]);
  await page.goto("/devices");
  await page.getByRole("link", { name: "Mac", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Mac", level: 1 })).toBeVisible();
  details.push(new URL(page.url()).pathname);

  await page.goto("/");
  await page.getByRole("button", { name: "Search" }).click();
  await page.keyboard.type("palette");
  await expect(page.getByRole("option", { name: "Palette", exact: true })).toBeVisible();
  // IDs are not searchable, only what is shown.
  await page.keyboard.press("Control+A");
  await page.keyboard.type(details[0]?.split("/").pop()?.slice(-8) ?? "missing");
  await expect(page.getByText("Nothing matches.")).toBeVisible();
  await page.keyboard.press("Escape");
});

test("dark mode follows the system unless one is picked", async () => {
  const dark = () => page.evaluate(() => document.documentElement.classList.contains("dark"));
  await page.emulateMedia({ colorScheme: "dark" });
  await expect.poll(dark).toBe(true);
  await page.emulateMedia({ colorScheme: "light" });
  await expect.poll(dark).toBe(false);

  await page.getByRole("button", { name: "Account menu" }).click();
  await page.getByRole("menuitem", { name: "Appearance" }).click();
  await page.getByRole("menuitemradio", { name: "Dark" }).click();
  await expect.poll(dark).toBe(true);
  await page.reload();
  await expect(page.getByRole("heading", { level: 1 }).first()).toBeVisible();
  await expect.poll(dark).toBe(true);

  await page.keyboard.press("Control+K");
  await page.keyboard.type("match system");
  await page.keyboard.press("Enter");
  await expect.poll(dark).toBe(false);
});

for (const scheme of ["light", "dark"] as const) {
  test(`every page meets WCAG 2.2 AA in ${scheme} mode`, async () => {
    await page.emulateMedia({ colorScheme: scheme });
    const found: string[] = [];
    for (const path of [...PAGES, ...details]) {
      await settle(page, path);
      found.push(...(await violations(page)).map((v) => `${path} ${v}`));
    }
    await page.keyboard.press("Control+K");
    await expect(page.getByRole("dialog", { name: "Command palette" })).toBeVisible();
    found.push(...(await violations(page)).map((v) => `palette ${v}`));
    await page.keyboard.press("Escape");
    expect(found).toEqual([]);
  });
}

test("narrow screens get a navigation drawer and rows as cards", async ({ browser }) => {
  const phone = await (
    await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true })
  ).newPage();
  await signIn(phone);
  await phone.getByRole("button", { name: "Toggle navigation" }).click();
  const drawer = phone.getByRole("dialog", { name: "Navigation" });
  await expect(drawer).toBeVisible();
  await drawer.getByRole("link", { name: "Administrators" }).click();
  await expect(drawer).toBeHidden();
  await expect(phone).toHaveURL(/\/settings\/admins$/);

  const row = phone.getByRole("row").filter({ hasText: "admin" }).first();
  expect(await row.evaluate((element) => getComputedStyle(element).display)).toBe("grid");
  // No sideways scrolling.
  const overflow = await phone.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(overflow).toBeLessThanOrEqual(0);

  const found: string[] = [];
  for (const path of ["/", "/vaults", "/settings/admins", "/settings/account"]) {
    await settle(phone, path);
    found.push(...(await violations(phone)).map((v) => `${path} ${v}`));
  }
  expect(found).toEqual([]);
  await phone.context().close();
});
