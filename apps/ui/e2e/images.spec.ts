import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { newConversation, say } from "./helpers";
import { png } from "./png";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const loaded = (page: Page) =>
  page.getByRole("img", { name: "A red box" }).evaluate((img: HTMLImageElement) => img.naturalWidth);

for (const [device, options] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`a bot shows an image in the thread, and it stays after a reload (${device})`, async ({
    veloce,
    browsers,
  }) => {
    await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
    const folder = join(veloce.home, "veloce-work");
    mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, "shot.png"), png(1200, 600));
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    await say(page, "atlas", `!call show_image ${JSON.stringify({ path: "shot.png", caption: "A red box" })}`);

    const image = page.getByRole("img", { name: "A red box" });
    await expect(image).toBeVisible();
    await expect(page.getByText("A red box", { exact: true })).toBeVisible();
    expect(await loaded(page)).toBe(1200);
    // In the column of the thread, not past it.
    const box = (await image.boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(options.viewport!.width);
    await page.screenshot({ path: `/var/tmp/orion-shot/image-${device}.png` });

    await page.reload();
    await expect(image).toBeVisible();
    expect(await loaded(page)).toBe(1200);

    // A click enlarges it.
    await image.click();
    await expect(page.getByRole("dialog").getByRole("img")).toBeVisible();
  });
}

test("an image gone from the cache is said so", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
  const folder = join(veloce.home, "veloce-work");
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, "shot.png"), png(40, 40));
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(page, "atlas", `!call show_image ${JSON.stringify({ path: "shot.png" })}`);
  await expect(page.getByRole("img", { name: "shot.png" })).toBeVisible();
  // The cache of the server is emptied (the browser would still hold its own copy).
  rmSync(join(veloce.root, "cache"), { recursive: true, force: true });
  await page.route("**/api/attachments/*", (route) => route.fulfill({ status: 404, body: "" }));
  await page.reload();
  await expect(page.getByText("Image no longer available")).toBeVisible();
  // The browser reports the 404 of the picture: expected here.
  expect(browsers.problems.splice(0)).toEqual([
    "error: Failed to load resource: the server responded with a status of 404 (Not Found)",
  ]);
});
