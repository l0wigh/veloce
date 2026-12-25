// What commands really changed on disk: the chips under a turn and the Code tab
// of the side view, live and after a reload.
import type { Page } from "@playwright/test";
import { newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const shell = (command: string) => `!call shell ${JSON.stringify({ command })}`;

/** Each turn ends before the next message: one command, one turn. */
async function run(page: Page, command: string, turn: number) {
  await say(page, "runner", shell(command));
  await expect(page.locator(".steps")).toHaveCount(turn);
  await expect(page.getByRole("button", { name: "Stop", exact: true })).toHaveCount(0);
}

for (const [device, options] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`${device}: what a shell command changes is in the Code tab, after a reload too`, async ({ veloce, browsers }) => {
    await veloce.install({ runner: bot("runner", "yolo", `["shell"]`) });
    const page = await browsers.paired(options);
    await newConversation(page, "runner");

    await run(page, "printf 'one\\ntwo\\n' > notes.txt; printf 'bye\\n' > old.txt", 1);
    await run(page, "sed -i s/two/deux/ notes.txt", 2);
    await run(page, "rm old.txt; printf '\\0\\1' > data.bin; echo KEY=secret-value > .env", 3);

    const check = async () => {
      const chips = page.locator(".refs .ref");
      await expect(chips.filter({ hasText: "notes.txt" })).toHaveText([/\+2 −0/, /\+1 −1/]);
      await expect(chips.filter({ hasText: "old.txt" })).toHaveText([/\+1 −0/, /\+0 −1/]);

      await chips.filter({ hasText: "notes.txt" }).last().click();
      const panel = device === "phone" ? page.getByRole("dialog", { name: "Side panel" }) : page.getByRole("complementary", { name: "Side panel" });
      await expect(panel.getByRole("tab", { name: /Code/ })).toHaveAttribute("aria-selected", "true");
      const files = panel.getByRole("list", { name: "Changed files" }).getByRole("button");
      await expect(files).toHaveCount(4);
      await expect(files.filter({ hasText: "notes.txt" })).toContainText("new");
      await expect(files.filter({ hasText: "old.txt" })).toContainText("deleted");

      // The chip chose the file: its diffs, the second one from `sed`.
      await expect(panel.getByRole("heading", { name: "Changed by runner" })).toBeVisible();
      await expect(panel).toContainText("sed -i s/two/deux/ notes.txt");
      await expect(panel.locator("pre .line.del")).toHaveText(["-two\n"]);
      await expect(panel.locator("pre .line.add").last()).toHaveText("+deux\n");

      await files.filter({ hasText: "data.bin" }).click();
      await expect(panel).toContainText("Binary file: no diff.");
      await files.filter({ hasText: ".env" }).click();
      await expect(panel).toContainText("its content is neither copied nor sent");
      await expect(page.locator("body")).not.toContainText("+KEY=secret-value");

      expect(await page.evaluate(() => document.body.scrollWidth <= document.body.clientWidth)).toBe(true);
      await panel.getByRole("button", { name: "Close the panel" }).click();
    };

    await check();
    await page.reload();
    await check();
  });
}

test("more than six files: the rest is counted, the panel has them all", async ({ veloce, browsers }) => {
  await veloce.install({ runner: bot("runner", "yolo", `["shell"]`) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "runner");
  await run(page, "for i in 1 2 3 4 5 6 7 8 9; do echo $i > f$i.txt; done", 1);
  await expect(page.locator(".refs .ref")).toHaveCount(7);
  await page.getByRole("button", { name: "+3 files" }).click();
  const panel = page.getByRole("complementary", { name: "Side panel" });
  await expect(panel.getByRole("list", { name: "Changed files" }).getByRole("button")).toHaveCount(9);
});
