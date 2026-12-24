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
    await expect(page.getByText(/^\(mock\) /)).toBeVisible();
    expect(existsSync(join(veloce.home, "projects", "demo", "made.txt"))).toBe(true);
    await page.goto("/");
    await expect(page.getByText("atlas · demo")).toBeVisible();
  });

  test(`a missing folder is created at the start (${name})`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas") });
    const app = join(veloce.home, "projects", "new", "app");
    const page = await browsers.paired(device);
    await page.goto("/new");
    await page.getByRole("button", { name: "Change" }).click();
    await expect(page.getByText("If it does not exist, it is created")).toBeVisible();
    await page.getByLabel("Folder path").fill("~/projects/new/app");
    await page.getByRole("button", { name: "Open", exact: true }).click();
    await expect(page.getByText(/folder .*projects\/new\/app not found/)).toBeVisible();
    expect(existsSync(join(veloce.home, "projects"))).toBe(false);
    await page.getByRole("button", { name: "Start the conversation" }).click();
    await expect(page).toHaveURL(/\/c\/\d+$/);
    await say(page, "atlas", write("made.txt", "here"));
    await expect(page.getByText(/^\(mock\) /)).toBeVisible();
    expect(existsSync(join(app, "made.txt"))).toBe(true);
  });

  test(`a missing relative folder is refused (${name})`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas") });
    const page = await browsers.paired(device);
    await page.goto("/new");
    await page.getByRole("button", { name: "Change" }).click();
    await page.getByLabel("Folder path").fill("new/app");
    await page.getByRole("button", { name: "Start the conversation" }).click();
    await expect(page.getByText("absolute path expected")).toBeVisible();
    await expect(page).toHaveURL(/\/new$/);
    await expect(page.getByLabel("Folder path")).toHaveValue("new/app");
  });
}
