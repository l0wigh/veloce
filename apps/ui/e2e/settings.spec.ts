import { newConversation, say } from "./helpers";
import { bot, expect, PHONE, test } from "./veloce";

test("language, theme, usage and provider key", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/usage");
  await expect(page.getByText("Nothing used during this period.")).toBeVisible();
  await newConversation(page, "atlas");
  await say(page, "atlas", "count me");
  await expect(page.getByText("(mock) count me")).toBeVisible();

  await page.goto("/settings/usage");
  await expect(page.getByText("atlas mock")).toBeVisible();
  await page.getByRole("combobox", { name: "Period" }).selectOption("7d");
  await expect(page.getByText("atlas mock")).toBeVisible();

  await page.goto("/settings/providers");
  const card = page.locator(".card", { hasText: "Anthropic" });
  await expect(card.getByText("Not connected")).toBeVisible();
  await card.getByRole("button", { name: "Add key" }).click();
  await page.getByRole("dialog").locator("input").fill("sk-test");
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("Key saved.")).toBeVisible();
  // The badge follows, without leaving the page.
  await expect(card.getByText("Connected", { exact: true })).toBeVisible();

  await page.goto("/settings/appearance");
  await page.getByLabel("Theme").selectOption("daylight");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "daylight");
  await page.getByLabel("Language").selectOption("fr");
  await expect(page.getByRole("heading", { name: "Apparence" })).toBeVisible();
  await page.reload();
  await expect(page.getByRole("heading", { name: "Apparence" })).toBeVisible();
  await expect(page.locator("html")).toHaveAttribute("lang", "fr");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "daylight");
  await page.getByRole("link", { name: "Retour" }).click();
  await expect(page).toHaveURL(/\/settings$/);
  await expect(page.getByRole("heading", { name: "Réglages" })).toBeVisible();
  await expect(page.getByText("Fournisseurs d'IA", { exact: true })).toBeVisible();
});

test("spending limits", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/limits");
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

test("a spending limit being typed outlives a reconnection", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/limits");
  const day = page.getByLabel("Per day, in US dollars");
  await day.fill("5");
  await veloce.stop();
  await expect(page.getByText("Offline", { exact: true })).toBeAttached();
  await veloce.start();
  await expect(page.getByText("Offline", { exact: true })).toBeHidden({ timeout: 20_000 });
  // The time the limits would take to be read again.
  await page.waitForTimeout(500);
  await expect(day).toHaveValue("5");
  await page.getByRole("button", { name: "Save limits" }).click();
  await expect(page.getByText("Limits saved.")).toBeVisible();
  await page.reload();
  await expect(day).toHaveValue("5");
});
