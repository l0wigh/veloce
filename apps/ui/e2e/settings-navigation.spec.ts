import type { Page } from "@playwright/test";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const CATEGORIES = [
  ["Appearance", "/settings/appearance"],
  ["AI providers", "/settings/providers"],
  ["MCP servers", "/settings/mcp"],
  ["Usage and cost", "/settings/usage"],
  ["Spending limits", "/settings/limits"],
  ["Devices", "/settings/devices"],
  ["Application", "/settings/application"],
] as const;

/** The links of the summary, not those of the sidebar or the mobile dock. */
const links = (page: Page) => page.locator(".categories a");

for (const [name, options, columns] of [
  ["desktop", DESKTOP, 2],
  ["phone", PHONE, 1],
] as const) {
  test(`${name}: the settings summary opens every category, with a working back link and reload`, async ({
    veloce,
    browsers,
  }) => {
    await veloce.install({ atlas: bot("atlas") });
    const page = await browsers.paired(options);
    await page.goto("/settings");

    await expect(links(page)).toHaveCount(CATEGORIES.length);
    await expect(page.locator(".categories strong")).toHaveText(CATEGORIES.map(([title]) => title));
    expect(await links(page).evaluateAll((els) => els.map((el) => el.getAttribute("href")))).toEqual(
      CATEGORIES.map(([, href]) => href),
    );
    // A pixel icon in the link and a chevron at the end of every row.
    expect(await links(page).locator("svg").count()).toBe(CATEGORIES.length);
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
    if (columns === 2) {
      expect(boxes[0].y).toBe(boxes[1].y);
      expect(boxes[0].x).toBeLessThan(boxes[1].x);
    } else {
      expect(boxes.every((box, i) => i === 0 || box.y > boxes[i - 1].y)).toBe(true);
      expect(new Set(boxes.map((box) => box.x)).size).toBe(1);
      expect(new Set(boxes.map((box) => box.width)).size).toBe(1);
    }

    for (const [title, href] of CATEGORIES) {
      await page.goto("/settings");
      await page.locator(`.categories a[href="${href}"]`).click();
      await expect(page).toHaveURL(new RegExp(`${href}$`));
      await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
      await expect(page.getByRole("link", { name: "Back" })).toBeVisible();
      if (href === "/settings/devices") {
        await expect(page.getByRole("heading", { name: "Paired devices" })).toBeVisible();
        await expect(page.getByRole("heading", { name: "Notifications" })).toBeVisible();
      }
      await page.reload();
      await expect(page).toHaveURL(new RegExp(`${href}$`));
      await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
      await page.getByRole("link", { name: "Back" }).click();
      await expect(page).toHaveURL(/\/settings$/);
      await expect(links(page)).toHaveCount(CATEGORIES.length);
    }
  });
}

test("the bot editor manages MCP servers on their own category", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/bots/atlas");
  await page.getByRole("link", { name: "Manage the servers" }).click();
  await expect(page).toHaveURL(/\/settings\/mcp$/);
  await expect(page.getByText("No server yet.")).toBeVisible();
});
