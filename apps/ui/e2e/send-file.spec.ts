import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { newConversation, say } from "./helpers";
import { tappable } from "./mockup";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

for (const [device, options] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`a bot sends a file and the human downloads it (${device})`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
    const folder = join(veloce.home, "veloce-work");
    mkdirSync(folder, { recursive: true });
    const bytes = Buffer.from([0, 1, 2, 255, 254, 80, 75, 3, 4]);
    const name = "a-rather-long-report-name-with-many-words-in-it-2026.zip";
    writeFileSync(join(folder, name), bytes);
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    await say(page, "atlas", `!call send_file ${JSON.stringify({ path: name, caption: "The report" })}`);

    const card = page.getByRole("region", { name: /^(File|Fichier)$/ });
    await expect(card).toBeVisible();
    await expect(card.getByText("The report", { exact: true })).toBeVisible();
    const key = card.getByRole("link", { name: `Download ${name}` });
    await expect(key).toHaveAttribute("download", name);
    // A key a finger can hit, and no sideways scroll.
    expect((await key.boundingBox())!.height).toBeGreaterThanOrEqual(32);
    expect(await tappable(key)).toBe(true);
    const box = (await card.boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(options.viewport!.width);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
    await page.screenshot({ path: `/var/tmp/orion-shot/send-file-${device}.png` });

    const [download] = await Promise.all([page.waitForEvent("download"), key.click()]);
    expect(download.suggestedFilename()).toBe(name);
    expect(readFileSync((await download.path())!)).toEqual(bytes);

    // Still there after a reload.
    await page.reload();
    await expect(card).toBeVisible();
  });
}

test("a folder is refused and stays a plain tool card", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
  const folder = join(veloce.home, "veloce-work");
  mkdirSync(join(folder, "sub"), { recursive: true });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(page, "atlas", `!call send_file ${JSON.stringify({ path: "sub" })}`);
  await page.getByRole("button", { name: /send_file.*Error/ }).click();
  await expect(page.getByText(/make an archive with the shell first/)).toBeVisible();
  await expect(page.getByRole("link", { name: /^Download/ })).toHaveCount(0);
});
