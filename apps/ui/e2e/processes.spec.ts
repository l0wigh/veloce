// A `keep` command: shown, stopped, run again, and ended with the server.
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

/** Gone, or only waiting to be reaped. */
function gone(pid: string) {
  const status = `/proc/${pid}/status`;
  return !existsSync(status) || readFileSync(status, "utf8").includes("State:\tZ");
}

for (const [name, size] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`${name}: a kept process is shown, stopped, run again, and ends with the server`, async ({
    veloce,
    browsers,
  }) => {
    await veloce.install({ coder: bot("coder", "yolo", `["shell"]`) });
    const page = await browsers.open(size);
    await page.goto(await veloce.openLink());
    await newConversation(page, "coder");

    const file = join(veloce.root, "pid");
    const command = `echo $$ > ${file}; echo ready; sleep 30`;
    await say(page, "coder", `!call shell ${JSON.stringify({ command, keep: true })}`);
    await expect(page.getByText("(mock)").first()).toBeVisible();
    const pid = () => readFileSync(file, "utf8").trim();
    const first = pid();

    const list = size === PHONE ? "Processes" : "Running processes";
    if (size === PHONE) await page.goto(veloce.url);
    await page.getByRole("button", { name: `${list} 1` }).click();
    const entry = page.getByRole("listitem", { name: "p1" });
    await expect(entry).toContainText("coder · running");
    await entry.getByRole("button", { name: "Last lines" }).click();
    await expect(entry.locator("pre")).toContainText("ready");

    await entry.getByRole("button", { name: "Stop" }).click();
    await expect(entry).toContainText("coder · stopped");
    expect(gone(first)).toBe(true);
    await entry.getByRole("button", { name: "Run again" }).click();
    await expect(entry).toContainText("coder · running");
    await expect.poll(pid).not.toBe(first);
    const second = pid();

    // SIGTERM, as systemd sends it: the group is in no one else's reach.
    const start = Date.now();
    await veloce.stop();
    expect(Date.now() - start).toBeLessThan(6000);
    expect(gone(second)).toBe(true);
    await veloce.start();
    await page.reload();
    await page.getByRole("button", { name: list }).click();
    await expect(entry).toContainText("coder · stopped");
    await entry.getByRole("button", { name: "Clear" }).click();
    await expect(page.getByRole("button", { name: list })).toHaveCount(0);
  });
}
