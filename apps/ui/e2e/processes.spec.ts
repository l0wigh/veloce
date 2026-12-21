// A short `keep` command: shown while it runs, then gone from the interface.
import { newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

for (const [name, size] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`${name}: a kept process appears, ends, and its button disappears`, async ({
    veloce,
    browsers,
  }) => {
    await veloce.install({ coder: bot("coder", "yolo", `["shell"]`) });
    const page = await browsers.open(size);
    await page.goto(await veloce.openLink());
    await newConversation(page, "coder");

    const list = size === PHONE ? "Processes" : "Running processes";
    const button = page.getByRole("button", { name: `${list} 1` });

    await say(page, "coder", `!call shell ${JSON.stringify({ command: "sleep 5", keep: true })}`);
    // On a narrow screen the button lives on the conversations screen.
    if (size === PHONE) await page.goto(veloce.url);
    await expect(button).toBeVisible();
    await button.click();

    const entry = page.getByRole("listitem", { name: "p1" });
    await expect(entry).toContainText("coder");
    await entry.getByRole("button", { name: "Last lines" }).click();
    await expect(entry.getByRole("button", { name: "Stop" })).toBeVisible();

    // Once the command is over, the entry and the button are gone.
    await expect(entry).toHaveCount(0);
    await expect(page.getByRole("button", { name: list })).toHaveCount(0);
  });
}
