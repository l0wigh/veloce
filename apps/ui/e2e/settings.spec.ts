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

test("spending limits", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings");
  const turn = page.getByLabel("Per turn, in US dollars");
  const day = page.getByLabel("Per day, in US dollars");
  const save = page.getByRole("button", { name: "Save limits" });
  await expect(turn).toHaveValue("");
  await turn.fill("-1");
  await expect(page.getByText("Type an amount of 0 or more")).toBeVisible();
  await expect(save).toBeDisabled();
  await turn.fill("0,5");
  await day.fill("0");
  const steps = page.getByLabel("Tool steps per turn");
  await expect(steps).toHaveValue("200");
  await steps.fill("1001");
  await expect(save).toBeDisabled();
  await steps.fill("300");
  await save.click();
  await expect(page.getByText("Limits saved.")).toBeVisible();
  await page.reload();
  await expect(turn).toHaveValue("0.5");
  await expect(day).toHaveValue("0");
  await expect(steps).toHaveValue("300");
  await expect(page.getByText("do not apply to bots and conversations on Claude Code")).toBeVisible();

  // The trial provider is billed by the token: nothing may be called.
  await newConversation(page, "atlas");
  await say(page, "atlas", "count me");
  await expect(page.getByText("Daily spending limit reached")).toBeVisible();
});
