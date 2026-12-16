import { existsSync, mkdirSync } from "node:fs";
import { join } from "node:path";
import { say, write } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

for (const [name, device] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`work in a ~/… folder (${name})`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas") });
    mkdirSync(join(veloce.home, "projects", "demo"), { recursive: true });
    const page = await browsers.paired(device);
    await page.goto("/new");
    await page.getByRole("button", { name: "Change" }).click();
    await page.getByLabel("Folder path").fill("~/projects");
    await page.getByRole("button", { name: "Open", exact: true }).click();
    await expect(page.getByRole("button", { name: "demo" })).toBeVisible();
    await page.getByLabel("Folder path").fill("~/projects/demo");
    await page.getByRole("button", { name: "Start the conversation" }).click();
    await expect(page).toHaveURL(/\/c\/\d+$/);
    await say(page, "atlas", write("made.txt", "here"));
    await expect(page.getByText("Done", { exact: true })).toBeVisible();
    expect(existsSync(join(veloce.home, "projects", "demo", "made.txt"))).toBe(true);
    await page.goto("/");
    await expect(page.getByText("atlas · demo")).toBeVisible();
  });
}
