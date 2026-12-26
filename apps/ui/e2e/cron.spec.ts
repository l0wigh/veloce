// The page of the scheduled jobs: add, change, pause and remove a job; run it, stop it, read its
// past runs; and the ticket of a run in the overview.
import { mkdirSync, readFileSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join, resolve } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import { bot, DESKTOP, expect, PHONE, test, type Veloce } from "./veloce";

const SHOTS = resolve(import.meta.dirname, "../test-results/cron");

interface Job {
  id: string;
  enabled: boolean;
  schedule: string;
  prompt: string;
  catch_up: boolean;
  dedicated: boolean;
  conversation?: number | null;
}

/** A `[[cron]]` table, to put after a bot file. */
const job = (name: string, schedule: string, prompt: string) =>
  `\n[[cron]]\nname = "${name}"\nschedule = "${schedule}"\nprompt = "${prompt}"\n`;

const jobs = (veloce: Veloce) => veloce.rpc<Job[]>("cron.list");
const file = (veloce: Veloce) => readFileSync(join(veloce.data, "bots", "atlas.toml"), "utf8");
const card = (page: Page, id: string) => page.locator(`[data-job="${id}"]`);

/** A toast is read, then put away: it must not cover what is clicked next. */
async function toast(page: Page, text: string | RegExp) {
  const note = page.locator(".toast").filter({ hasText: text });
  await expect(note).toBeVisible();
  await note.click();
  await expect(note).toHaveCount(0);
}

/** The form opens on plain choices; the expression is one tick away. */
const ADVANCED = "Use a cron expression (advanced)";

test("a job added from the menu, a schedule refused first", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await page.getByRole("link", { name: "Scheduled jobs", exact: true }).click();
  await expect(page).toHaveURL(/\/cron$/);
  await expect(page.getByText("No scheduled job yet")).toBeVisible();

  await page.getByRole("button", { name: "+ New" }).click();
  const form = page.getByRole("dialog", { name: "New scheduled job" });
  // A label begins with the name of its field; the help of a field may name another.
  const field = (label: string) => form.getByLabel(new RegExp(`^${label}`));
  const add = form.getByRole("button", { name: "Add the job" });
  await field("Bot").selectOption("atlas");
  await field("Name").fill("daily");
  await expect(field("Schedule")).toHaveCount(0);
  await form.getByRole("checkbox", { name: ADVANCED }).check();
  await field("Schedule").fill("every morning");
  await expect(add).toBeDisabled();
  await field("What the bot is asked").fill("say hello");
  await add.click();
  await expect(form.getByRole("alert")).toContainText("invalid schedule");
  expect(await jobs(veloce)).toEqual([]);

  // What was typed stays: only the schedule is to fix.
  await field("Schedule").fill("*/5 * * * *");
  await add.click();
  await expect(form).toHaveCount(0);
  await toast(page, "Scheduled job added.");
  const daily = card(page, "atlas/daily");
  await expect(daily).toContainText("*/5 * * * *");
  await expect(daily).toContainText("say hello");
  await expect(daily).toContainText("active");
  await expect(daily).toContainText("Its own, made at the first run");
  expect(file(veloce)).toContain('name = "daily"');
});

test("a schedule in plain choices: every day at a time, then some days of the week", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/cron");
  await page.getByRole("button", { name: "+ New" }).click();
  const added = page.getByRole("dialog", { name: "New scheduled job" });
  await added.getByLabel(/^Name/).fill("news");
  await added.getByLabel("Frequency").selectOption({ label: "Every day" });
  await added.getByLabel(/^What the bot is asked/).fill("read the news");
  // No time, no job.
  await added.getByLabel("Time", { exact: true }).fill("");
  await expect(added.getByRole("button", { name: "Add the job" })).toBeDisabled();
  await added.getByLabel("Time", { exact: true }).fill("07:45");
  await added.getByRole("button", { name: "Add the job" }).click();
  await toast(page, "Scheduled job added.");
  expect((await jobs(veloce)).map((j) => [j.id, j.schedule])).toEqual([["atlas/news", "45 7 * * *"]]);
  expect(file(veloce)).toContain('schedule = "45 7 * * *"');
  const news = card(page, "atlas/news");
  await expect(news).toContainText(/Every day at 7:45\sAM/);
  await expect(news).toContainText("45 7 * * *");

  // Opened again: the same choices; another frequency keeps the time.
  await news.getByRole("button", { name: "Change" }).click();
  const form = page.getByRole("dialog", { name: "Change news" });
  await expect(form.getByRole("checkbox", { name: ADVANCED })).not.toBeChecked();
  await expect(form.getByLabel("Frequency")).toHaveValue("day");
  await expect(form.getByLabel("Time", { exact: true })).toHaveValue("07:45");
  await form.getByLabel("Frequency").selectOption({ label: "Every week" });
  const day = (name: string) => form.getByRole("group", { name: "Days of the week" }).getByRole("button", { name });
  await expect(day("Monday")).toHaveAttribute("aria-pressed", "true");
  await day("Monday").click();
  await expect(form.getByRole("alert")).toHaveText("Choose at least one day.");
  await expect(form.getByRole("button", { name: "Save" })).toBeDisabled();
  await day("Sunday").click();
  await day("Wednesday").click();
  await form.getByRole("button", { name: "Save" }).click();
  await toast(page, "Scheduled job saved.");
  expect((await jobs(veloce))[0].schedule).toBe("45 7 * * 3,0");
});

test("a schedule the plain choices cannot say opens as it is, and is kept as it is", async ({ veloce, browsers }) => {
  const odd = "*/20 9-17 * * 1-5";
  // Another way to write a plain choice: only a new choice rewrites it.
  const named = "00 09 * * MON-FRI";
  await veloce.install({ atlas: bot("atlas") + job("odd", odd, "look") + job("named", named, "look") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/cron");

  await card(page, "atlas/odd").getByRole("button", { name: "Change" }).click();
  let form = page.getByRole("dialog", { name: "Change odd" });
  const advanced = form.getByRole("checkbox", { name: ADVANCED });
  await expect(advanced).toBeChecked();
  // Going back to the choices would lose it.
  await expect(advanced).toBeDisabled();
  await expect(form).toContainText("This expression has no equivalent in plain choices");
  await expect(form.getByLabel(/^Schedule/)).toHaveValue(odd);
  await expect(form.getByLabel("Frequency")).toHaveCount(0);
  await form.getByLabel(/^What the bot is asked/).fill("look closer");
  await form.getByRole("button", { name: "Save" }).click();
  await toast(page, "Scheduled job saved.");

  await card(page, "atlas/named").getByRole("button", { name: "Change" }).click();
  form = page.getByRole("dialog", { name: "Change named" });
  await expect(form.getByLabel("Frequency")).toHaveValue("weekday");
  await form.getByLabel(/^What the bot is asked/).fill("look closer");
  await form.getByRole("button", { name: "Save" }).click();
  await toast(page, "Scheduled job saved.");

  const kept = Object.fromEntries((await jobs(veloce)).map((j) => [j.id, [j.schedule, j.prompt]]));
  expect(kept).toEqual({ "atlas/odd": [odd, "look closer"], "atlas/named": [named, "look closer"] });
  expect(file(veloce)).toContain(`schedule = "${odd}"`);
  expect(file(veloce)).toContain(`schedule = "${named}"`);
});

test("a job changed, paused, resumed, then removed", async ({ veloce, browsers }) => {
  await veloce.install({
    atlas: bot("atlas") + job("daily", "0 9 * * *", "say hello") + job("weekly", "0 9 * * 1", "sum up"),
  });
  const { id } = await veloce.rpc<{ id: number }>("conversation.create", { bot: "atlas" });
  await veloce.rpc("conversation.rename", { conversation: id, title: "Reports" });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/cron");
  const daily = card(page, "atlas/daily");

  await daily.getByRole("button", { name: "Change" }).click();
  const form = page.getByRole("dialog", { name: "Change daily" });
  await expect(form.getByLabel("Frequency")).toHaveValue("day");
  await expect(form.getByLabel("Time", { exact: true })).toHaveValue("09:00");
  await form.getByRole("checkbox", { name: ADVANCED }).check();
  await expect(form.getByLabel(/^Schedule/)).toHaveValue("0 9 * * *");
  await form.getByLabel(/^Schedule/).fill("30 7 * * *");
  await form.getByLabel(/^What the bot is asked/).fill("say good morning");
  await form.getByLabel(/^Conversation/).selectOption(String(id));
  await form.getByRole("checkbox", { name: /Catch up/ }).check();
  await form.getByRole("button", { name: "Save" }).click();
  await toast(page, "Scheduled job saved.");
  await expect(daily).toContainText("30 7 * * *");
  await expect(daily).toContainText("say good morning");
  await expect(daily.getByRole("link", { name: "Reports" })).toBeVisible();
  expect(file(veloce)).toContain('schedule = "30 7 * * *"');

  await daily.getByRole("button", { name: "Pause" }).click();
  await expect(daily).toContainText("paused");
  await expect(daily.getByRole("button", { name: "Run now" })).toBeDisabled();
  expect((await jobs(veloce)).map((j) => [j.id, j.enabled])).toEqual([
    ["atlas/daily", false],
    ["atlas/weekly", true],
  ]);
  // It all survives a restart, which reads the bot file again.
  await veloce.stop();
  await veloce.start();
  expect((await jobs(veloce))[0]).toMatchObject({
    enabled: false,
    schedule: "30 7 * * *",
    prompt: "say good morning",
    catch_up: true,
    conversation: id,
  });
  await page.reload();
  await daily.getByRole("button", { name: "Resume" }).click();
  await expect(daily).toContainText("active");

  const weekly = card(page, "atlas/weekly");
  await weekly.getByRole("button", { name: "Remove" }).click();
  await page.getByRole("dialog", { name: "Remove weekly?" }).getByRole("button", { name: "Remove" }).click();
  await toast(page, "Scheduled job weekly removed.");
  await expect(weekly).toHaveCount(0);
  expect((await jobs(veloce)).map((j) => j.id)).toEqual(["atlas/daily"]);
  expect(file(veloce)).not.toContain('name = "weekly"');
});

test("the page loads the jobs again when it is opened", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/cron");
  await expect(page.getByText("No scheduled job yet")).toBeVisible();
  // Away inside the application, a job comes from elsewhere (a bot, the command line).
  await page.getByRole("link", { name: "Bots", exact: true }).click();
  await expect(page).toHaveURL(/\/bots$/);
  await veloce.rpc("cron.add", { bot: "atlas", name: "late", schedule: "0 9 * * *", prompt: "hi" });
  await page.goBack();
  await expect(card(page, "atlas/late")).toBeVisible();
});

test("a run started elsewhere shows at once, is stopped, and stays in the past runs", async ({
  veloce,
  browsers,
}) => {
  // A model that never answers: the run goes on until it is stopped.
  const model = createServer((request, response) => {
    if (request.url !== "/v1/models") return;
    response.writeHead(200, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ data: [{ id: "m" }] }));
  });
  await new Promise<void>((done) => model.listen(0, "127.0.0.1", done));
  try {
    const url = `http://127.0.0.1:${(model.address() as AddressInfo).port}/v1`;
    await veloce.install(
      { atlas: `name = "atlas"\nprovider = "s"\nmodel = "m"\ntools = []\n` + job("slow", "0 9 * * *", "work") },
      `[providers.s]\nkind = "openai"\nbase_url = "${url}"\n`,
    );
    const page = await browsers.paired(DESKTOP);
    await page.goto("/cron");
    const slow = card(page, "atlas/slow");
    await expect(slow).toContainText("active");
    await veloce.rpc("cron.run", { id: "atlas/slow" });
    await expect(slow.locator(".head")).toContainText("running", { timeout: 5000 });
    await expect(slow.getByRole("button", { name: "Run now" })).toHaveCount(0);
    await slow.getByRole("button", { name: "Stop" }).click();
    await toast(page, "Run stopped.");
    await expect(slow.locator(".head")).toContainText("active");
    await slow.getByText("Past runs (1)").click();
    await expect(slow.locator('.runs li[data-state="stopped"]')).toBeVisible();
  } finally {
    model.closeAllConnections();
    model.close();
  }
});

test("« Run now » writes in the conversation of the job; the overview shows a cron ticket", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ atlas: bot("atlas") + job("hello", "0 9 * * *", "say hello") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/cron");
  const hello = card(page, "atlas/hello");
  await hello.getByRole("button", { name: "Run now" }).click();
  await toast(page, "Run started.");
  await hello.getByText("Past runs (1)").click();
  await expect(hello.locator('.runs li[data-state="done"]')).toContainText("(mock) say hello");

  const [listed] = await jobs(veloce);
  expect(listed.dedicated).toBe(true);
  await hello.locator("dd a").click();
  await expect(page).toHaveURL(new RegExp(`/c/${listed.conversation}$`));
  await expect(page.getByText("(mock) say hello")).toBeVisible();

  await page.goto("/overview");
  const ticket = page.locator("li.task");
  await expect(ticket).toHaveAttribute("data-state", "done");
  await expect(ticket.locator(".task-detail")).toContainText("Scheduled task");
  await expect(ticket.locator(".task-detail")).not.toContainText("Subagent");
});

test("on phones: five icon-only tabs, the current one is marked, nothing is cut", async ({
  veloce,
  browsers,
}) => {
  mkdirSync(SHOTS, { recursive: true });
  await veloce.install({
    atlas: bot("atlas") + job("daily", "0 9 * * 1-5", "Read the news of the day and sum them up in ten lines."),
  });
  const page = await browsers.paired(PHONE);
  await page.evaluate(() => localStorage.setItem("veloce.locale", "fr"));
  await page.goto("/cron");
  await expect(page.getByRole("heading", { name: "Tâches planifiées", level: 1 })).toBeVisible();
  await expect(card(page, "atlas/daily")).toBeVisible();
  const bar = page.locator("nav");
  for (const width of [320, 390]) {
    await page.setViewportSize({ width, height: 700 });
    const barBox = (await bar.boundingBox())!;
    expect(barBox.width).toBe(258);
    expect(barBox.height).toBe(50);
    for (const [name, path] of [
      ["Activité", "/overview"],
      ["Discussions", "/"],
      ["Bots", "/bots"],
      ["Réglages", "/settings"],
      ["Tâches planifiées", "/cron"],
    ]) {
      await bar.getByRole("link", { name, exact: true }).click();
      await expect(page).toHaveURL(new RegExp(path + "$"));
      const current = bar.locator('[aria-current="page"]');
      await expect(current).toHaveCount(1);
      await expect(current).toHaveAccessibleName(name);
      expect(await bar.evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
      expect(await bar.locator("a").evaluateAll((links) => links.map((a) => (a.textContent ?? "").trim()))).toEqual(["", "", "", "", ""]);
      expect(await bar.locator("a").evaluateAll((all) => all.filter((a) => a.scrollWidth > a.clientWidth).length)).toBe(0);
      await expect.poll(async () => {
        const active = await current.boundingBox();
        const thumb = await bar.locator(".mnav-thumb").boundingBox();
        return active && thumb ? Math.abs(active.x - thumb.x) + Math.abs(active.y - thumb.y) : 100;
      }).toBeLessThanOrEqual(1);
    }
    await page.screenshot({ path: SHOTS + "/cron-" + width + ".png" });
  }
  await page.getByRole("button", { name: "Modifier" }).click();
  await expect(page.getByRole("dialog", { name: "Modifier daily" })).toBeVisible();
  await page.screenshot({ path: SHOTS + "/form-390.png" });
});

test("a job opens a new dated conversation at each run", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") + job("audit", "0 4 * * *", "look around") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/cron");
  const audit = card(page, "atlas/audit");
  await audit.getByRole("button", { name: "Change" }).click();
  const form = page.getByRole("dialog", { name: "Change audit" });
  await form.getByLabel(/^Conversation/).selectOption({ label: "A new one at each run" });
  await expect(form.getByLabel(/^Title of the conversations/)).toHaveValue("audit ({date})");
  await form.getByLabel(/^Title of the conversations/).fill("Audit ({date})");
  await form.getByRole("button", { name: "Save" }).click();
  await toast(page, "Scheduled job saved.");
  await expect(audit).toContainText("New at each run: Audit ({date})");
  expect(file(veloce)).toContain('title = "Audit ({date})"');

  for (let i = 0; i < 2; i++) {
    await audit.getByRole("button", { name: "Run now" }).click();
    await toast(page, "Run started.");
    await expect.poll(async () => (await veloce.rpc<unknown[]>("conversation.list")).length).toBe(i + 1);
    await expect(audit.locator(".head")).toContainText("active");
  }
  const made = await veloce.rpc<{ title: string }[]>("conversation.list");
  for (const c of made) expect(c.title).toMatch(/^Audit \(\d{4}-\d\d-\d\d\)$/);
  // The title is kept by a change of something else.
  await audit.getByRole("button", { name: "Change" }).click();
  await form.getByLabel(/^What the bot is asked/).fill("look closer");
  await form.getByRole("button", { name: "Save" }).click();
  await expect(audit).toContainText("look closer");
  expect(file(veloce)).toContain('title = "Audit ({date})"');
});

test("a job that did not start says why on its card, until it runs", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") + job("daily", "0 9 * * *", "say hello") + job("other", "0 9 * * *", "hi") });
  // Its time passes while the server is stopped.
  await veloce.stop();
  const db = new DatabaseSync(join(veloce.data, "veloce.db"));
  db.prepare("UPDATE cronjobs SET next_run = ? WHERE id = 'atlas/daily'").run(Math.floor(Date.now() / 1000) - 7200);
  db.close();
  await veloce.start();

  mkdirSync(SHOTS, { recursive: true });
  const page = await browsers.paired({ ...PHONE, viewport: { width: 360, height: 740 } });
  await page.goto("/cron");
  const daily = card(page, "atlas/daily");
  await expect(daily.getByRole("alert")).toContainText("Did not start");
  await expect(daily.getByRole("alert")).toContainText("Veloce was not running at that time.");
  await expect(card(page, "atlas/other")).toBeVisible();
  await expect(card(page, "atlas/other").getByRole("alert")).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
  await page.screenshot({ path: `${SHOTS}/missed-360.png` });

  await daily.getByRole("button", { name: "Run now" }).click();
  await toast(page, "Run started.");
  await expect(daily.getByRole("alert")).toHaveCount(0);
});

test("a last run that failed is told on the card", async ({ veloce, browsers }) => {
  const model = createServer((_, response) => {
    response.writeHead(400, { "Content-Type": "application/json" });
    response.end(JSON.stringify({ error: { message: "refused" } }));
  });
  await new Promise<void>((done) => model.listen(0, "127.0.0.1", done));
  try {
    const url = `http://127.0.0.1:${(model.address() as AddressInfo).port}/v1`;
    await veloce.install(
      { atlas: `name = "atlas"\nprovider = "s"\nmodel = "m"\ntools = []\n` + job("daily", "0 9 * * *", "work") },
      `[providers.s]\nkind = "openai"\nbase_url = "${url}"\n`,
    );
    const page = await browsers.paired(DESKTOP);
    await page.goto("/cron");
    const daily = card(page, "atlas/daily");
    await daily.getByRole("button", { name: "Run now" }).click();
    await expect(daily.getByRole("alert")).toContainText("The last run failed", { timeout: 15_000 });
  } finally {
    model.closeAllConnections();
    model.close();
  }
});
