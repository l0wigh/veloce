import { newConversation, say } from "./helpers";
import { bot, expect, PHONE, test } from "./veloce";

test("language, theme, usage and provider key", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings");
  await expect(page.getByText("Nothing used during this period.")).toBeVisible();
  await newConversation(page, "atlas");
  await say(page, "atlas", "count me");
  await expect(page.getByText("(mock) count me")).toBeVisible();

  await page.goto("/settings");
  await expect(page.getByText("atlas mock")).toBeVisible();
  await page.getByLabel("Period").selectOption("7d");
  await expect(page.getByText("atlas mock")).toBeVisible();

  await page.getByRole("button", { name: "Add key" }).first().click();
  await page.getByRole("dialog").locator("input").fill("sk-test");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Key saved.")).toBeVisible();

  await page.getByLabel("Theme").selectOption("daylight");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "daylight");
  await page.getByLabel("Language").selectOption("fr");
  await expect(page.getByRole("heading", { name: "Réglages" })).toBeVisible();
  await page.reload();
  await expect(page.getByRole("heading", { name: "Réglages" })).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "fr");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "daylight");
});
