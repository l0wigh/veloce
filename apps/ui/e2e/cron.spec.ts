// The Cron jobs group of the Settings page: add, list, enable and disable,
// remove, run now; and the ticket of a run in the overview.
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { bot, DESKTOP, expect, test, type Veloce } from "./veloce";

interface Job {
  id: string;
  enabled: boolean;
  conversation?: number | null;
}

/** A `[[cron]]` table, to put after a bot file. */
const job = (name: string, schedule: string, prompt: string) =>
  `\n[[cron]]\nname = "${name}"\nschedule = "${schedule}"\nprompt = "${prompt}"\n`;

const jobs = (veloce: Veloce) => veloce.rpc<Job[]>("cron.list");
const file = (veloce: Veloce) => readFileSync(join(veloce.data, "bots", "atlas.toml"), "utf8");

/** The « Cron jobs » group of the Settings page. */
const group = (page: Page) =>
  page.getByRole("heading", { name: "Cron jobs", exact: true }).locator("xpath=..");

/** The line of a job in the table, found by its name. */
const line = (page: Page, name: string) =>
  group(page)
    .locator("tbody tr")
    .filter({ has: page.locator("td.job > b", { hasText: new RegExp(`^${name}$`) }) });

/** A toast is read, then put away: it must not cover what is clicked next. */
async function toast(page: Page, text: string | RegExp) {
  const note = page.locator(".toast").filter({ hasText: text });
  await expect(note).toBeVisible();
  await note.click();
  await expect(note).toHaveCount(0);
}

test("a job added through the form, a schedule refused first", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/settings");
  const cron = group(page);
  const form = cron.locator("form");
  // A label begins with the name of its field; the help of a field may name another.
  const field = (label: string) => form.getByLabel(new RegExp(`^${label}`));
  const add = form.getByRole("button", { name: "Add the job" });
  await expect(cron.getByText("No cron job yet.")).toBeVisible();

  await field("Bot").selectOption("atlas");
  await field("Name").fill("daily");
  await field("Schedule").fill("every morning");
  await field("Prompt").fill("say hello");
  await add.click();
  await toast(page, /invalid schedule/);
  expect(await jobs(veloce)).toEqual([]);

  // What was typed stays: only the schedule is to fix.
  await field("Schedule").fill("*/5 * * * *");
  await add.click();
  await toast(page, "Cron job added.");
  const row = line(page, "daily");
  await expect(row).toContainText("atlas");
  await expect(row).toContainText("*/5 * * * *");
  await expect(row.locator(".prompt")).toHaveText("say hello");
  await expect(row).toContainText("Its own conversation, made at the first run");
  await expect(row.getByRole("checkbox", { name: "Enabled" })).toBeChecked();
  await expect(field("Name")).toHaveValue("");

  expect((await jobs(veloce)).map((j) => j.id)).toEqual(["atlas/daily"]);
  expect(file(veloce)).toContain('name = "daily"');
});

test("a job disabled, then removed", async ({ veloce, browsers }) => {
  await veloce.install({
    atlas: bot("atlas") + job("daily", "0 9 * * *", "say hello") + job("weekly", "0 9 * * 1", "sum up"),
  });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/settings");
  const daily = line(page, "daily");
  const enabled = daily.getByRole("checkbox", { name: "Enabled" });
  await expect(group(page).locator("tbody tr")).toHaveCount(2);
  await expect(enabled).toBeChecked();
  await expect(daily.getByRole("button", { name: "Run now" })).toBeEnabled();

  await enabled.uncheck();
  await expect
    .poll(async () => (await jobs(veloce)).map((j) => [j.id, j.enabled]))
    .toEqual([
      ["atlas/daily", false],
      ["atlas/weekly", true],
    ]);
  await expect(daily.getByRole("button", { name: "Run now" })).toBeDisabled();
  await page.reload();
  await expect(enabled).not.toBeChecked();

  const weekly = line(page, "weekly");
  await weekly.getByRole("button", { name: "Remove" }).click();
  const sure = page.getByRole("dialog", { name: "Remove atlas/weekly?" });
  await sure.getByRole("button", { name: "Remove" }).click();
  await toast(page, "Cron job atlas/weekly removed.");
  await expect(weekly).toHaveCount(0);
  expect((await jobs(veloce)).map((j) => j.id)).toEqual(["atlas/daily"]);
  expect(file(veloce)).not.toContain('name = "weekly"');
});

test("the page loads the jobs again when it is opened", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/settings");
  await expect(group(page).getByText("No cron job yet.")).toBeVisible();
  // Away inside the application, a job comes from elsewhere (a bot, the command line).
  await page.getByRole("link", { name: /^Devices/ }).click();
  await expect(page).toHaveURL(/\/settings\/devices$/);
  await veloce.rpc("cron.add", { bot: "atlas", name: "late", schedule: "0 9 * * *", prompt: "hi" });
  await page.goBack();
  await expect(line(page, "late")).toBeVisible();
});

test("« Run now » writes in the conversation of the job; the overview shows a cron ticket", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ atlas: bot("atlas") + job("hello", "0 9 * * *", "say hello") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/settings");
  const row = line(page, "hello");
  await row.getByRole("button", { name: "Run now" }).click();
  await toast(page, "Run started (ticket 1).");
  await expect(row).toContainText("#1");

  const [listed] = await jobs(veloce);
  expect(listed.conversation).toBeTruthy();
  const link = row.getByRole("link", { name: `In its conversation #${listed.conversation}` });
  await link.click();
  await expect(page).toHaveURL(new RegExp(`/c/${listed.conversation}$`));
  await expect(page.getByText("(mock) say hello")).toBeVisible();

  await page.goto("/overview");
  const ticket = page.locator("li.task");
  await expect(ticket).toHaveAttribute("data-state", "done");
  await expect(ticket.locator(".task-detail")).toContainText("cron");
  await expect(ticket.locator(".task-detail")).not.toContainText("subagent");
});
