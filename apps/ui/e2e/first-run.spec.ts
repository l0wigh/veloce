import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fakeOpenAI } from "./fake-openai";
import { say } from "./helpers";
import { DESKTOP, expect, PHONE, test } from "./veloce";

for (const [name, device] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`from no bot to the first answer (${name})`, async ({ veloce, browsers }) => {
    const service = await fakeOpenAI("sk-test");
    try {
      await veloce.install(
        {},
        `[providers.local]\nkind = "openai"\nbase_url = "${service.url}"\napi_key_env = "LOCAL_API_KEY"\n`,
      );
      // Not `paired`: it waits for the navigation, and a phone hides it as soon
      // as the setup opens.
      const page = await browsers.open(device);
      await page.goto(await veloce.openLink());
      await expect(page).toHaveURL(/\/setup$/);
      await page.getByRole("button", { name: /^local/ }).click();
      await page.getByLabel("API key").fill("sk-test");
      await page.getByRole("button", { name: "Continue" }).click();
      await expect(page.getByRole("combobox", { name: "Model", exact: true })).toBeVisible();
      await page.getByRole("button", { name: "Continue" }).click();
      await page.getByLabel(/^Name/).fill("My Helper");
      await page.getByRole("button", { name: "Start chatting" }).click();
      await expect(page).toHaveURL(/\/c\/\d+$/);
      await say(page, "My-Helper", "Hi there");
      await expect(page.getByText("Hello from the fake model.")).toBeVisible();
      const bot = readFileSync(join(veloce.data, "bots", "My-Helper.toml"), "utf8");
      expect(bot).toContain('provider = "local"');
    } finally {
      service.close();
    }
  });
}
