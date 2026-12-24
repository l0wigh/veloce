import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bot, expect, PHONE, test } from "./veloce";

test("a damaged bot file is shown, and the other bots go on", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas"), chef: bot("chef") });
  const file = join(veloce.data, "bots/chef.toml");
  const good = readFileSync(file, "utf8");
  const page = await browsers.paired(PHONE);
  writeFileSync(file, 'name = "chef"\nprovider = ');
  await page.goto("/bots");
  const alert = page.getByRole("alert").filter({ hasText: "chef" });
  await expect(alert).toContainText("chef.toml");
  await expect(page.getByRole("link", { name: /atlas/ })).toBeVisible();
  await expect(page.getByRole("link", { name: /chef/ })).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);

  // Repaired, it is back without a restart.
  writeFileSync(file, good);
  await page.reload();
  await expect(page.getByRole("link", { name: /chef/ })).toBeVisible();
  await expect(alert).toHaveCount(0);
});
