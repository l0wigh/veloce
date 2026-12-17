import { chmodSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { bot, expect, PHONE, test } from "./veloce";

test("a tool cut on the rights page stays cut, on a phone", async ({ veloce, browsers }) => {
  const names = ["atlas", "a-rather-long-bot-name", "chef", "zoe"];
  await veloce.install(
    Object.fromEntries(names.map((name) => [name, bot(name, "smart", `["all"]`)])),
  );
  const file = join(veloce.data, "bots/atlas.toml");
  const read = () => readFileSync(file, "utf8");
  const page = await browsers.paired({ ...PHONE, viewport: { width: 360, height: 740 } });
  await page.goto("/bots");
  await page.getByRole("button", { name: "Rights" }).click();
  await expect(page).toHaveURL(/\/rights$/);

  const shell = page.getByRole("checkbox", { name: "Run commands on the computer, atlas" });
  await expect(shell).toBeChecked();
  await shell.click();
  const web = page.getByRole("checkbox", { name: "Open web pages, atlas" });
  await web.click();
  await expect.poll(read).toContain('"-http_fetch"');
  expect(read()).toContain('"-shell"');
  await page.reload();
  await expect(shell).not.toBeChecked();
  await expect(web).not.toBeChecked();

  // The page never scrolls sideways, only the table does.
  const overflow = () =>
    page.evaluate(() =>
      [document.documentElement, document.querySelector("table")!.closest(".column")!.parentElement!]
        .map((e) => e.scrollWidth - e.clientWidth),
    );
  expect(await overflow()).toEqual([0, 0]);

  // Large enough for a finger, and the names of the tools stay in place.
  const cell = (await shell.locator("..").boundingBox())!;
  expect(Math.min(cell.width, cell.height)).toBeGreaterThanOrEqual(40);
  const tool = page.getByRole("rowheader", { name: "Read files" });
  const before = (await tool.boundingBox())!.x;
  const moved = await page.locator("table").evaluate((table) => {
    table.parentElement!.scrollLeft = 9999;
    return table.parentElement!.scrollLeft;
  });
  expect(moved).toBeGreaterThan(0);
  expect((await tool.boundingBox())!.x).toBe(before);

  const all = page.getByRole("checkbox", { name: "Run commands on the computer, All" });
  const mixed = () => all.evaluate((e: HTMLInputElement) => e.indeterminate);
  expect(await mixed()).toBe(true);
  await all.click();
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  expect(await mixed()).toBe(true);
  await all.click();
  await page.getByRole("dialog").getByRole("button", { name: "Allow everywhere" }).click();
  await expect(all).toBeChecked();
  await expect(shell).toBeChecked();
  expect(await mixed()).toBe(false);
  await expect.poll(read).not.toContain('"-shell"');

  // A refused change: the box comes back and the error stays.
  chmodSync(file, 0o444);
  await shell.click();
  await expect(page.getByRole("alert").filter({ hasText: "not saved" })).toBeVisible();
  await expect(shell).toBeChecked();
  chmodSync(file, 0o644);
});
