import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fakeOpenAI } from "./fake-openai";
import { newConversation, say } from "./helpers";
import type { Page } from "@playwright/test";
import { bot, DESKTOP, expect, MOCK, PHONE, test } from "./veloce";

/** The editor has four tabs; only the panel of the current one is shown. */
const openTab = async (page: Page, name: string | RegExp) => {
  const tab = page.getByRole("tab", { name });
  await tab.click();
  await expect(tab).toHaveAttribute("aria-selected", "true");
};

for (const [name, device] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`create, edit and delete a bot (${name})`, async ({ veloce, browsers }) => {
    const service = await fakeOpenAI("sk-test");
    await veloce.install(
      { atlas: bot("atlas") },
      `${MOCK}[providers.local]\nkind = "openai"\nbase_url = "${service.url}"\napi_key_env = "LOCAL_API_KEY"\n`,
    );
    const read = (path: string) => readFileSync(join(veloce.data, path), "utf8");
    const page = await browsers.paired(device);
    await page.goto("/bots");
    await page.getByRole("button", { name: "New bot" }).click();
    await page.getByLabel(/^Name/).fill("chef");
    await expect(page.getByRole("tab")).toHaveText(["Identity & Appearance", "AI & Model", "Rights & MCP", "Caution & Advanced"]);
    await openTab(page, "AI & Model");
    await page.getByRole("combobox", { name: "Provider" }).selectOption("local");
    // Without its key, the provider lists nothing.
    await page.getByLabel(/^API key/).fill("sk-test");
    await page.getByRole("button", { name: "Save the key" }).click();
    await page.getByRole("combobox", { name: "Model", exact: true }).selectOption("tiny-model");
    await page.getByRole("button", { name: /^Thinking:/ }).click();
    await page.getByRole("option", { name: "Light" }).click();
    await openTab(page, /^Identity/);
    // What was typed before going to another tab is still there.
    await expect(page.getByLabel(/^Name/)).toHaveValue("chef");
    await page.getByLabel(/^Personality/).fill("A patient cook.");
    await page.getByLabel(/^Role/).fill("  Head cook ");
    await page.getByRole("button", { name: "Create the bot" }).click();
    await expect(page).toHaveURL(/\/bots$/);
    await expect(page.getByRole("link", { name: /chef/ })).toBeVisible();
    expect(read("bots/chef.toml")).toContain('reasoning = "low"');
    expect(read("bots/chef.toml")).toContain('role = "Head cook"');
    await expect(page.getByRole("link", { name: /chef/ })).toContainText("Head cook");
    expect(read("personas/chef.md")).toContain("A patient cook.");

    await page.getByRole("link", { name: /chef/ }).click();
    await expect(page.getByLabel(/^Personality/)).toHaveValue(/A patient cook\./);
    await page.getByLabel(/^Personality/).fill("A hurried cook.");
    await openTab(page, "AI & Model");
    await expect(page.getByRole("button", { name: "Thinking: Light" })).toBeVisible();
    await openTab(page, /^Caution/);
    await page.getByRole("radio", { name: /Almost always/ }).check();
    await page.getByRole("button", { name: "Save", exact: true }).click();
    await expect(page).toHaveURL(/\/bots$/);
    expect(read("personas/chef.md")).toContain("A hurried cook.");
    expect(read("bots/chef.toml")).toContain('policy = "strict"');

    await newConversation(page, "chef");
    await say(page, "chef", "soup?");
    await expect(page.getByText("Hello from the fake model.")).toBeVisible();
    await expect(page.locator("article header .role")).toHaveText("Head cook");

    await page.goto("/bots");
    await page.getByRole("button", { name: "Delete chef" }).click();
    await page.getByRole("dialog").getByLabel(/Also erase/).check();
    await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
    await expect(page.getByRole("link", { name: /chef/ })).toBeHidden();
    expect(existsSync(join(veloce.data, "bots/chef.toml"))).toBe(false);
    await page.goto("/");
    await expect(page.getByText("No conversation yet")).toBeVisible();
    service.close();
  });
}
