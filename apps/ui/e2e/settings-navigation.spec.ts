import type { Page } from "@playwright/test";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const CATEGORIES = [
  ["Appearance", "/settings/appearance"],
  ["AI providers", "/settings/providers"],
  ["Voice", "/settings/voice"],
  ["MCP servers", "/settings/mcp"],
  ["Usage and cost", "/settings/usage"],
  ["Spending limits", "/settings/limits"],
  ["Devices", "/settings/devices"],
  ["Application", "/settings/application"],
] as const;

async function devices(page: Page) {
  await expect(page.getByRole("heading", { name: "Paired devices" })).toBeVisible();
  await expect(page.getByRole("heading", { name: "Notifications" })).toBeVisible();
}

test("phone: the settings summary opens every category, with a working back link and reload", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  /** The links of the summary, not those of the tab bar. */
  const links = page.locator(".categories a");
  await page.goto("/settings");

  await expect(links).toHaveCount(CATEGORIES.length);
  await expect(page.locator(".categories strong")).toHaveText(CATEGORIES.map(([title]) => title));
  expect(await links.evaluateAll((els) => els.map((el) => el.getAttribute("href")))).toEqual(
    CATEGORIES.map(([, href]) => href),
  );
  // An icon in the link and a chevron at the end of every row.
  expect(await links.locator("svg").count()).toBe(CATEGORIES.length);
  expect(await page.locator(".categories > li > svg").count()).toBe(CATEGORIES.length);
  const descriptions = page.locator(".categories .description");
  await expect(descriptions).toHaveCount(CATEGORIES.length);
  expect(await descriptions.evaluateAll((els) => els.every((el) => (el.textContent ?? "").trim().length > 0))).toBe(true);
  await expect(page.getByLabel("Theme")).toHaveCount(0);
  const boxes = await page.locator(".categories > li").evaluateAll((els) =>
    els.map((el) => {
      const r = el.getBoundingClientRect();
      return { x: r.x, y: r.y, width: r.width };
    }),
  );
  expect(boxes.every((box, i) => i === 0 || box.y > boxes[i - 1].y)).toBe(true);
  expect(new Set(boxes.map((box) => box.x)).size).toBe(1);
  expect(new Set(boxes.map((box) => box.width)).size).toBe(1);

  for (const [title, href] of CATEGORIES) {
    await page.goto("/settings");
    await page.locator(`.categories a[href="${href}"]`).click();
    await expect(page).toHaveURL(new RegExp(`${href}$`));
    await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
    await expect(page.getByRole("link", { name: "Back" })).toBeVisible();
    await expect(page.getByRole("navigation", { name: "Settings categories" })).toBeHidden();
    if (href === "/settings/devices") await devices(page);
    await page.reload();
    await expect(page).toHaveURL(new RegExp(`${href}$`));
    await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
    await page.getByRole("link", { name: "Back" }).click();
    await expect(page).toHaveURL(/\/settings$/);
    await expect(links).toHaveCount(CATEGORIES.length);
  }
});

test("desktop: the categories stay beside each of them, and /settings opens the first", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/bots");
  await page.getByRole("link", { name: "Settings", exact: true }).click();
  await expect(page).toHaveURL(/\/settings\/appearance$/);
  // The way back is not caught by the redirection.
  await page.goBack();
  await expect(page).toHaveURL(/\/bots$/);

  await page.goto("/settings");
  await expect(page).toHaveURL(/\/settings\/appearance$/);
  const side = page.getByRole("navigation", { name: "Settings categories" });
  const links = side.getByRole("link");
  await expect(links).toHaveText(CATEGORIES.map(([title]) => title));
  expect(await links.evaluateAll((els) => els.map((el) => el.getAttribute("href")))).toEqual(
    CATEGORIES.map(([, href]) => href),
  );
  expect(await links.locator("svg").count()).toBe(CATEGORIES.length);

  // From the last one to the first: each click changes the screen.
  for (const [title, href] of [...CATEGORIES].reverse()) {
    await side.getByRole("link", { name: title, exact: true }).click();
    for (const again of [false, true]) {
      if (again) await page.reload();
      await expect(page).toHaveURL(new RegExp(`${href}$`));
      await expect(page.getByRole("heading", { name: title, exact: true, level: 1 })).toBeVisible();
      await expect(side.locator('[aria-current="page"]')).toHaveText([title]);
      await expect(page.getByRole("link", { name: "Back" })).toBeHidden();
    }
    if (href === "/settings/devices") await devices(page);
    // On the left of the content, whole, and nothing is cut.
    const nav = (await side.boundingBox())!;
    const content = (await page.locator(".split > .content").boundingBox())!;
    expect(nav.x + nav.width).toBeLessThanOrEqual(content.x);
    expect(await links.evaluateAll((els) => els.filter((el) => el.scrollWidth > el.clientWidth).length)).toBe(0);
  }
});

test("the bot editor manages MCP servers on their own category", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/bots/atlas");
  await page.getByRole("tab", { name: "Rights & MCP" }).click();
  await page.getByRole("link", { name: "Manage the servers" }).click();
  await expect(page).toHaveURL(/\/settings\/mcp$/);
  await expect(page.getByText("No server yet.")).toBeVisible();
});
