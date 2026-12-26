// Goal mode, from `/goal` to the card at the end, with a bot that only calls
// the tools it is told to (the mock provider). The objective is what it is
// told to do on the first turn; the nudges that follow are not directives, so
// its next turns only talk: two of them stop the goal ("no progress").
// The reviewer needs answers of its own: `service()` stands for the models then.
import { mkdirSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const TOOLS = `["read", "write", "edit", "shell"]`;
const SLOW = `!call shell ${JSON.stringify({ command: "sleep 30" })}`;
const QUICK = `!call shell ${JSON.stringify({ command: "true" })}`;
const ASKS = `!call ask_user ${JSON.stringify({
  questions: [{ title: "Which format?", header: "Format", kind: "single", options: ["CSV", "JSON"] }],
})}`;
const DONE = `!call goal_done ${JSON.stringify({ report: "- 38 files moved\n- Tests: `412` pass" })}`;

const prompt = (page: Page) => page.getByRole("textbox", { name: "Message atlas" });
const windowOf = (page: Page) => page.getByRole("dialog", { name: "Start the goal" });
const bar = (page: Page) => page.getByRole("region", { name: "Goal", exact: true });
const card = (page: Page, kind: "reported" | "stopped" | "done") => page.locator(`[data-goal-card="${kind}"]`);
/** The send key of the prompt (the card of a question has its own). */
const send = (page: Page) => page.locator("form").getByRole("button", { name: "Send", exact: true });
const idle = (page: Page) => expect(send(page)).toBeVisible();

/** `/goal <objective>` + Enter: the window opens, and "Start" starts. */
async function launch(page: Page, objective: string) {
  await prompt(page).fill(`/goal ${objective}`);
  await prompt(page).press("Enter");
  await expect(windowOf(page)).toBeVisible();
  await windowOf(page).getByRole("button", { name: "Start", exact: true }).click();
  await expect(windowOf(page)).toHaveCount(0);
}

test("/goal opens the window, ready: Start has the focus and Enter starts", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");

  // The command is listed while typed.
  await prompt(page).fill("/go");
  await expect(page.getByRole("option", { name: /goal/ })).toBeVisible();

  // Typed and sent: nothing is sent, the window opens, and the text stays until it starts.
  await prompt(page).fill(`/goal ${SLOW}`);
  await prompt(page).press("Enter");
  const win = windowOf(page);
  await expect(win).toBeVisible();
  await expect(win.getByText(SLOW)).toBeVisible();
  await expect(page.getByText("Turn 1/20")).toHaveCount(0);
  // Ready with the defaults; Start has the focus; no native number field.
  await expect(win.getByRole("button", { name: "Start", exact: true })).toBeFocused();
  await expect(win.getByText("Starts with: 20 turns")).toBeVisible();
  await expect(win.locator("input[type=number]")).toHaveCount(0);
  await expect(win.getByRole("button", { name: /^At most turns/ })).toContainText("20 turns");
  await expect(win.getByRole("button", { name: /^Spending cap/ })).toContainText("None");
  await expect(win.getByRole("button", { name: /^At most time/ })).toContainText("None");

  // Cancel closes, and the draft is still there.
  await win.getByRole("button", { name: "Cancel" }).click();
  await expect(win).toHaveCount(0);
  await expect(prompt(page)).toHaveValue(`/goal ${SLOW}`);
});

test("the rows: choices, Other… and its bounds, then the call carries them", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await prompt(page).fill(`/goal ${SLOW}`);
  await prompt(page).press("Enter");
  const win = windowOf(page);
  const row = (name: RegExp) => win.getByRole("button", { name });
  const start = win.getByRole("button", { name: "Start", exact: true });

  // A touch unfolds the choices of a row, with a tick on the chosen one.
  await row(/^At most turns/).click();
  await expect(win.getByRole("radio", { name: "20 turns" })).toBeChecked();
  // The list of choices takes the whole width of its row (a global `.row` once shrank it).
  const widths = await win.evaluate((r) => [r.querySelector(".item")!.clientWidth, r.querySelector(".choices")!.clientWidth]);
  expect(widths[1]).toBe(widths[0]);
  await win.getByRole("radio", { name: "50 turns" }).click();
  await expect(row(/^At most turns/)).toContainText("50 turns");

  // Other…: out of the bounds is an error, and Start waits.
  await win.getByRole("radio", { name: "Other…" }).click();
  const turns = win.getByRole("textbox", { name: "Other number of turns" });
  await turns.fill("300");
  await expect(win.getByRole("alert")).toContainText("Enter a whole number from 1 to 200.");
  await expect(row(/^At most turns/)).toContainText("Error");
  await expect(start).toBeDisabled();
  await expect(win.getByText("Fix the fields in error.")).toBeVisible();
  await turns.fill("35");
  await expect(win.getByRole("alert")).toHaveCount(0);
  await expect(row(/^At most turns/)).toContainText("35 turns");

  // The cap, with a comma, and the time, in hours.
  await row(/^Spending cap/).click();
  await win.getByRole("radio", { name: "Other…" }).click();
  await win.getByRole("textbox", { name: "Other cap, in dollars" }).fill("0");
  await expect(win.getByRole("alert")).toContainText("Enter an amount above 0.");
  await win.getByRole("textbox", { name: "Other cap, in dollars" }).fill("7,5");
  await expect(row(/^Spending cap/)).toContainText("$7.50");
  await row(/^At most time/).click();
  await win.getByRole("radio", { name: "Other…" }).click();
  await win.getByRole("textbox", { name: "Other time" }).fill("2");
  await expect(win.getByRole("alert")).toContainText("Enter between 5 min and 24 h.");
  await win.getByRole("combobox", { name: "Unit" }).selectOption("h");
  await expect(row(/^At most time/)).toContainText("2 h");
  await expect(win.getByText("Starts with: 35 turns · $7.50 · 2 h")).toBeVisible();

  await start.click();
  await expect(windowOf(page)).toHaveCount(0);
  // The bar carries the limits: spent and time, because they were set.
  const goal = bar(page);
  await expect(goal).toContainText("Turn 1/35");
  await expect(goal.getByRole("img", { name: "Running" })).toBeVisible();
  await expect(goal).toContainText("$0.00 / $7.50");
  await expect(goal).toContainText("/ 2 h");
  // Folded, then opened: the goal in full, the gauge, the keys.
  await expect(goal.getByRole("button", { name: "Stop the goal" })).toBeHidden();
  await goal.getByRole("button", { name: /Goal.*Turn 1\/35/ }).click();
  await expect(goal.getByText(SLOW)).toBeVisible();
  await expect(goal.getByRole("img", { name: "Spent" })).toBeVisible();
  await expect(goal.getByRole("button", { name: "Resume" })).toHaveCount(0);
  // The objective is also the first message of the conversation.
  await expect(page.getByText(SLOW).first()).toBeVisible();
  await goal.getByRole("button", { name: "Stop the goal" }).click();
  await expect(card(page, "stopped")).toBeVisible();
});

test("the menu + has an Objective entry that asks for the goal itself", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await page.getByRole("button", { name: "Goal", exact: true }).click();
  const win = windowOf(page);
  await expect(win).toBeVisible();
  // Nothing typed yet: the window asks, and Start waits for a goal.
  const field = win.getByRole("textbox", { name: "What the bot must reach" });
  await expect(field).toBeFocused();
  await expect(win.getByRole("button", { name: "Start", exact: true })).toBeDisabled();
  await field.fill(`${QUICK}`);
  await expect(win.getByRole("button", { name: "Start", exact: true })).toBeEnabled();
  await win.getByRole("button", { name: "Start", exact: true }).click();
  await expect(windowOf(page)).toHaveCount(0);

  // Nudges: thin neutral lines, not messages of the human; then two quiet turns stop it.
  await expect(card(page, "stopped")).toBeVisible();
  await expect(card(page, "stopped")).toContainText("No progress");
  await expect(card(page, "stopped")).toContainText("2 turns in a row without a tool call");
  await expect(card(page, "stopped")).toContainText("3 / 20");
  await expect(card(page, "stopped")).toContainText("subscription");
  await expect(page.locator("[data-nudge]")).toHaveText([/Turn 2\/20/, /Turn 3\/20/]);
  await expect(page.getByText("Keep working toward the goal")).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
  await idle(page);

  // From the history, all the same.
  await page.reload();
  await expect(page.locator("[data-nudge]")).toHaveCount(2);
  await expect(card(page, "stopped")).toContainText("No progress");
  // Another one may start: the card of the one before gives way.
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("button", { name: "Goal", exact: true })).toBeEnabled();
});

test("the time runs while the turn does and stops with it; the arrow points to where the panel goes", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await launch(page, SLOW);

  const goal = bar(page);
  await expect(goal.getByRole("img", { name: "Running" })).toBeVisible();
  // Folded: the panel opens above, the arrow points up (the glyph points down, turned half a turn).
  const arrow = goal.locator(".up");
  const turned = () => arrow.evaluate((e) => getComputedStyle(e).transform);
  await expect.poll(turned).toMatch(/^matrix\(-1, /);
  await goal.locator(".pill").click();
  await expect.poll(turned).toMatch(/^(none|matrix\(1, 0, 0, 1, 0, 0\))$/);

  const time = goal.locator(".row .m").nth(1);
  const seconds = async () => Number.parseInt((await time.textContent()) ?? "", 10);
  const first = await seconds();
  await expect.poll(seconds, { timeout: 8000 }).toBeGreaterThan(first + 1);
  // Stopped: the turn ends, the bar goes, nothing counts any more.
  await goal.getByRole("button", { name: "Stop the goal" }).click();
  await expect(card(page, "stopped")).toBeVisible();
  await expect(goal).toHaveCount(0);
});

test("a plan can be approved as a goal: the window is filled in, Cancel approves nothing, Start does both", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", `["read", "write", "edit"]`) });
  mkdirSync(join(veloce.home, "veloce-work"), { recursive: true });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  const proposal = JSON.stringify({ title: "Export CSV", plan: "## Goal\nExport the table." });
  await say(page, "atlas", `/plan !call present_plan ${proposal}`);
  const plan = page.locator('[data-plan="plan"]');
  const approve = page.getByRole("button", { name: "Approve and run", exact: true });
  const asGoal = page.getByRole("button", { name: "Approve as goal", exact: true });
  await expect(approve).toBeVisible();
  await expect(asGoal).toBeVisible();
  await idle(page);
  // The key is emerald, never amber: the pixel icon takes the accent colour.
  const icon = await asGoal.locator("svg").evaluate((e) => getComputedStyle(e).color);
  const accent = await page.evaluate(() => {
    const probe = document.createElement("span");
    probe.style.color = "var(--accent-text)";
    document.body.append(probe);
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  });
  expect(icon).toBe(accent);

  // The window opens filled in with the plan's title.
  await asGoal.click();
  const win = windowOf(page);
  await expect(win).toBeVisible();
  await expect(win.getByText("Run the approved plan: Export CSV")).toBeVisible();
  await expect(win.getByText("Starts with: 20 turns")).toBeVisible();

  // Cancel: nothing is approved, nothing started.
  await win.getByRole("button", { name: "Cancel" }).click();
  await expect(win).toHaveCount(0);
  await expect(approve).toBeVisible();
  await expect(plan.getByText("Approved", { exact: true })).toHaveCount(0);
  await expect(bar(page)).toHaveCount(0);
  await page.reload();
  await expect(approve).toBeVisible();
  await expect(page.locator("form.prompt-shell.is-plan")).toHaveCount(1);

  // Start: the plan is approved and the goal runs, in one go. The mock bot only talks,
  // so two turns later the goal stops on its own rules, and the plan stays approved.
  await asGoal.click();
  await windowOf(page).getByRole("button", { name: "Start", exact: true }).click();
  await expect(windowOf(page)).toHaveCount(0);
  await expect(plan.getByText("Approved", { exact: true })).toBeVisible();
  await expect(approve).toHaveCount(0);
  await expect(asGoal).toHaveCount(0);
  await expect(page.locator("form.prompt-shell.is-plan")).toHaveCount(0);
  await expect(card(page, "stopped")).toBeVisible();
  await expect(card(page, "stopped")).toContainText("Run the approved plan: Export CSV");
});

test("a question pauses the loop; the bar says it waits, then the report is confirmed", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await launch(page, ASKS);

  const goal = bar(page);
  await expect(goal).toContainText("Waiting for your answer");
  await expect(goal.getByRole("img", { name: "Running" })).toHaveCount(0);
  // In the list too: the question comes before the goal.
  await page.goto("/");
  const row = page.getByRole("listitem").filter({ hasText: "atlas" });
  await expect(row).toContainText("Waiting for your answer");
  await expect(row).not.toContainText("Goal running");
  await row.getByRole("link").first().click();

  // The human writes instead of answering: the next turn reports.
  await prompt(page).fill(DONE);
  await send(page).click();
  const reported = card(page, "reported");
  await expect(reported).toBeVisible();
  await expect(reported).toContainText("Reported");
  await expect(reported).toContainText("atlas says it is done");
  await expect(reported.getByText("38 files moved")).toBeVisible();
  await expect(reported.locator("code")).toHaveText("412");
  await expect(reported.getByText("Turns")).toBeVisible();
  await expect(reported.getByText("subscription")).toBeVisible();
  await expect(bar(page)).toHaveCount(0);
  // The report is the card, not a tool call.
  await expect(page.getByText("Use the tool goal_done")).toHaveCount(0);
  await idle(page);

  // Nothing is final until it is confirmed: it survives a reload.
  await page.reload();
  await expect(reported).toBeVisible();
  // The report alone throws no confetti: only the human's confirmation does.
  await expect(page.locator("[data-confetti]")).toHaveCount(0);
  await reported.getByRole("button", { name: "Goal reached" }).click();
  await expect(page.locator("[data-confetti]")).toHaveCount(1);
  await expect(card(page, "reported")).toHaveCount(0);
  const folded = card(page, "done");
  await expect(folded).toContainText("Goal reached");
  await expect(folded).toContainText("2 turns");
  await page.reload();
  await expect(card(page, "done")).toBeVisible();
  // The card keeps its place in the thread when messages follow, also after a reload.
  await prompt(page).fill("and after?");
  await send(page).click();
  await idle(page);
  for (const again of [false, true]) {
    if (again) await page.reload();
    const after = page.getByText("and after?", { exact: true });
    await expect(after).toBeVisible();
    const [cardBox, messageBox] = [await card(page, "done").boundingBox(), await after.boundingBox()];
    expect(cardBox!.y).toBeLessThan(messageBox!.y);
  }
});

test("Stop ends the goal and the turn under way; the card says who stopped it", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await launch(page, SLOW);

  const goal = bar(page);
  await expect(goal).toContainText("Turn 1/20");
  await expect(goal.getByRole("img", { name: "Running" })).toBeVisible();
  // In the list: "Goal running", in green.
  await page.goto("/");
  const row = page.getByRole("listitem").filter({ hasText: "atlas" });
  await expect(row).toContainText("Goal running");
  await row.getByRole("link").first().click();

  await goal.getByRole("button", { name: /Goal.*Turn 1/ }).click();
  await goal.getByRole("button", { name: "Stop the goal" }).click();
  const stopped = card(page, "stopped");
  await expect(stopped).toContainText("Stopped by you");
  await expect(stopped).toContainText("You pressed Stop during turn 1.");
  await expect(stopped).toContainText("1 / 20");
  await expect(bar(page)).toHaveCount(0);
  await idle(page);
  // A new one can start.
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("button", { name: "Goal", exact: true })).toBeEnabled();
  await page.keyboard.press("Escape");

  // Or this one goes on, at the next turn: the mock bot only talks, so it stops by itself.
  await stopped.getByRole("button", { name: "Resume", exact: true }).click();
  await expect(page.locator("[data-nudge]").first()).toHaveText(/Turn 2\/20/);
  await expect(card(page, "stopped")).toContainText("No progress");
  await expect(card(page, "stopped").getByRole("button", { name: "Resume", exact: true })).toBeEnabled();
});

type Verdict = { verdict: "done" | "continue" | "wait"; reason: string };
type Step = string | [tool: string, args: object];

/**
 * The models of a bot and of its reviewer, told what to answer: `steps` for
 * each call of a turn of the bot, `verdicts` for each review. Past the last
 * one, the bot says "Nothing more." and the reviewer agrees.
 */
async function service(steps: Step[], verdicts: Verdict[]) {
  const server = createServer((request, response) => {
    if (request.url === "/v1/models") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ data: [{ id: "lead" }, { id: "checker" }] }));
      return;
    }
    let body = "";
    request.on("data", (d) => (body += d));
    request.on("end", () => {
      const { model, tools } = JSON.parse(body) as { model: string; tools?: unknown[] };
      // A call without tools is not a turn: a summary, a title.
      const step: Step =
        model === "checker"
          ? JSON.stringify(verdicts.shift() ?? { verdict: "done", reason: "All is done." })
          : tools?.length
            ? (steps.shift() ?? "Nothing more.")
            : "ok";
      const text = typeof step === "string";
      const delta = text
        ? { content: step }
        : {
            tool_calls: [
              {
                index: 0,
                id: `call-${steps.length}`,
                type: "function",
                function: { name: step[0], arguments: JSON.stringify(step[1]) },
              },
            ],
          };
      response.writeHead(200, { "Content-Type": "text/event-stream" });
      response.write(`data: ${JSON.stringify({ choices: [{ delta }] })}\n\n`);
      const end = { choices: [{ delta: {}, finish_reason: text ? "stop" : "tool_calls" }] };
      response.end(`data: ${JSON.stringify(end)}\n\ndata: [DONE]\n\n`);
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return {
    config: `[providers.s]\nkind = "openai"\nbase_url = "http://127.0.0.1:${(server.address() as AddressInfo).port}/v1"\n`,
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

const REVIEWED = `name = "atlas"\nprovider = "s"\nmodel = "lead"\njudge_model = "checker"\ntools = ["read", "write"]\npolicy = "yolo"\n`;
/** Markup and a word without end: shown as they are, inside the page. */
const MISSING = `<img src=x onerror=alert(1)> <b>Tests</b> are missing in ${"a-very-long-name/".repeat(20)}`;

test("the reviewer ends the goal; a message leaves it reported, Continue starts it again", async ({ veloce, browsers }) => {
  const models = await service(
    ["Both files are moved.", "You are welcome.", "I looked again."],
    [
      { verdict: "done", reason: "Both files are in place." },
      { verdict: "done", reason: "Checked a second time." },
    ],
  );
  try {
    await veloce.install({ atlas: REVIEWED }, models.config);
    const page = await browsers.paired(DESKTOP);
    await newConversation(page, "atlas");
    await launch(page, "Move the files");
    const reported = card(page, "reported");
    await expect(reported).toContainText("The goal seems reached");
    await expect(reported.locator("[data-goal-note]")).toContainText("Both files are in place.");
    await expect(page.locator("[data-nudge]")).toHaveCount(0);
    await idle(page);

    // A message is an ordinary turn: the goal stays to confirm.
    await prompt(page).fill("thanks");
    await send(page).click();
    await expect(page.getByText("You are welcome.")).toBeVisible();
    await idle(page);
    await expect(reported).toBeVisible();
    await expect(page.locator("[data-nudge]")).toHaveCount(0);
    // Another goal could take its place.
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await expect(page.getByRole("button", { name: "Goal", exact: true })).toBeEnabled();
    await page.keyboard.press("Escape");

    // From the keyboard.
    await reported.getByRole("button", { name: "Continue", exact: true }).press("Enter");
    await expect(page.locator("[data-nudge]")).toHaveText([/Turn 2\/20/]);
    await expect(reported.locator("[data-goal-note]")).toContainText("Checked a second time.");
    await expect(reported).toContainText("2 / 20");
    // The card moved below the turn it reports on.
    const [cardBox, lineBox] = [await reported.boundingBox(), await page.locator("[data-nudge]").boundingBox()];
    expect(cardBox!.y).toBeGreaterThan(lineBox!.y);
    await reported.getByRole("button", { name: "Goal reached" }).click();
    await expect(card(page, "done")).toBeVisible();
  } finally {
    models.close();
  }
});

for (const [device, options] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`what is missing shows as plain text, then the bot waits for the human (${device})`, async ({ veloce, browsers }) => {
    const models = await service(
      ["Half of it.", "May I delete the old ones?", "Deleted."],
      [
        { verdict: "continue", reason: MISSING },
        { verdict: "wait", reason: `Your agreement is needed: ${MISSING}` },
        { verdict: "done", reason: MISSING },
      ],
    );
    try {
      await veloce.install({ atlas: REVIEWED }, models.config);
      const page = await browsers.paired(options);
      const fits = async () => {
        expect(await page.locator(".scroll").evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(options.viewport!.width);
      };
      await newConversation(page, "atlas");
      // The key, as Enter is a new line on a phone.
      await prompt(page).fill("/goal Move the files");
      await send(page).click();
      await windowOf(page).getByRole("button", { name: "Start", exact: true }).click();

      const reason = page.locator("[data-nudge-reason]");
      await expect(reason).toContainText("<img src=x onerror=alert(1)> <b>Tests</b> are missing");
      await expect(reason.locator("img, b")).toHaveCount(0);
      const goal = bar(page);
      await expect(goal).toContainText("Paused · the bot is waiting");
      await expect(goal.getByRole("img", { name: "Running" })).toHaveCount(0);
      await fits();
      await goal.getByRole("button", { name: /Goal.*Turn 2/ }).click();
      await expect(goal.locator("[data-goal-note]")).toContainText("Your agreement is needed");
      await expect(goal.locator("[data-goal-note] img")).toHaveCount(0);
      const width = await goal.evaluate((e) => ({ scroll: e.scrollWidth, client: e.clientWidth }));
      expect(width.scroll).toBeLessThanOrEqual(width.client);

      // The reason is in the history, and the list says why it is paused.
      await page.goto("/");
      const row = page.getByRole("listitem").filter({ hasText: "atlas" });
      await expect(row).toContainText("Goal paused: the bot is waiting.");
      await row.getByRole("link").first().click();
      await expect(reason).toBeVisible();

      await goal.getByRole("button", { name: /Goal.*Turn 2/ }).click();
      await goal.getByRole("button", { name: "Resume", exact: true }).click();
      const reported = card(page, "reported");
      await expect(reported.locator("[data-goal-note]")).toContainText("are missing");
      await expect(reported.locator("[data-goal-note] img")).toHaveCount(0);
      await idle(page);
      await fits();
      for (const name of ["Continue", "Goal reached"]) {
        const key = (await reported.getByRole("button", { name, exact: true }).boundingBox())!;
        expect(key.x + key.width).toBeLessThanOrEqual(options.viewport!.width);
        if (device === "phone") expect(key.height).toBeGreaterThanOrEqual(44);
      }
    } finally {
      models.close();
    }
  });
}

test("a goal from a plan is confirmed once, on its card, with or without a report of the plan", async ({ veloce, browsers }) => {
  const models = await service(
    [
      ["present_plan", { title: "Export CSV", plan: "## Goal\nExport the table." }],
      "The export is there.",
      ["plan_done", { report: "- Export added" }],
    ],
    [
      { verdict: "done", reason: "The export works." },
      { verdict: "done", reason: "The report is precise." },
    ],
  );
  try {
    await veloce.install({ atlas: REVIEWED }, models.config);
    mkdirSync(join(veloce.home, "veloce-work"), { recursive: true });
    const page = await browsers.paired(DESKTOP);
    await newConversation(page, "atlas");
    await say(page, "atlas", "/plan export the table");
    await page.getByRole("button", { name: "Approve as goal", exact: true }).click();
    await windowOf(page).getByRole("button", { name: "Start", exact: true }).click();

    // The reviewer concluded: no report of the plan, but the goal can be confirmed or go on.
    const reported = card(page, "reported");
    const finish = page.getByRole("button", { name: "Plan done", exact: true });
    await expect(reported).toContainText("The export works.");
    await expect(page.locator('[data-plan="report"]')).toHaveCount(0);
    await expect(reported.getByRole("button", { name: "Goal reached" })).toBeEnabled();
    await reported.getByRole("button", { name: "Continue", exact: true }).click();

    // Reported with the plan: the text is in the plan's card, the keys in the goal's.
    const report = page.locator('[data-plan="report"]');
    await expect(report).toContainText("Export added");
    await expect(reported).toBeVisible();
    await expect(reported).not.toContainText("Export added");
    await expect(finish).toHaveCount(0);
    await reported.getByRole("button", { name: "Goal reached" }).click();
    await expect(card(page, "done")).toBeVisible();
    await expect(page.locator('[data-plan="plan"]').getByText("Done", { exact: true })).toBeVisible();
    await expect(finish).toHaveCount(0);
  } finally {
    models.close();
  }
});

test("a restart pauses the goal: grey, with Resume, and the list says so", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await launch(page, SLOW);
  await expect(bar(page).getByRole("img", { name: "Running" })).toBeVisible();

  await veloce.stop();
  await veloce.start();
  const goal = bar(page);
  await expect(goal).toContainText("Paused · restart");
  await expect(goal.getByRole("img", { name: "Running" })).toHaveCount(0);
  await goal.getByRole("button", { name: /Goal.*Turn/ }).click();
  await expect(goal.getByText("Nothing starts by itself")).toBeVisible();
  await expect(goal.getByText("Paused · server restarted")).toBeVisible();
  // Never amber: the pause is grey.
  const tone = await goal.locator(".pill .st").evaluate((e) => getComputedStyle(e).color);
  const amber = await page.evaluate(() => {
    const probe = document.createElement("i");
    probe.style.color = "var(--accent-warn)";
    document.body.append(probe);
    const color = getComputedStyle(probe).color;
    probe.remove();
    return color;
  });
  expect(tone).not.toBe(amber);

  await page.goto("/");
  const row = page.getByRole("listitem").filter({ hasText: "atlas" });
  await expect(row).toContainText("Goal paused");
  await expect(row).toContainText("server restarted");
  await row.getByRole("link").first().click();

  // Resume: the loop starts again by the human's hand only.
  await goal.getByRole("button", { name: /Goal.*Turn/ }).click();
  await goal.getByRole("button", { name: "Resume" }).click();
  await expect(goal.getByRole("button", { name: "Resume" })).toHaveCount(0);
  await expect(card(page, "stopped")).toBeVisible();
  await idle(page);
});

test("on a phone the window and the bar fit, and the keys are touch size", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(PHONE);
  await newConversation(page, "atlas");
  await prompt(page).fill(`/goal ${SLOW}`);
  await page.getByRole("button", { name: "Send" }).click();
  const win = windowOf(page);
  await expect(win).toBeVisible();
  const box = await win.boundingBox();
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(390);
  await win.getByRole("button", { name: "Start", exact: true }).click();
  const goal = bar(page);
  await expect(goal.getByRole("img", { name: "Running" })).toBeVisible();
  // The size of the bar of the calls: one line.
  const folded = await goal.boundingBox();
  expect(folded!.height).toBeLessThanOrEqual(42);
  const width = await goal.evaluate((e) => ({ scroll: e.scrollWidth, client: e.clientWidth }));
  expect(width.scroll).toBeLessThanOrEqual(width.client);
  await goal.getByRole("button", { name: /Goal.*Turn 1/ }).click();
  const stop = await goal.getByRole("button", { name: "Stop the goal" }).boundingBox();
  expect(stop!.height).toBeGreaterThanOrEqual(40);
  await goal.getByRole("button", { name: "Stop the goal" }).click();
  await expect(card(page, "stopped")).toBeVisible();
});

test("a tap leaves no hover background: choices, keys and the bar come back to rest", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(PHONE);
  expect(await page.evaluate(() => matchMedia("(hover: hover) and (pointer: fine)").matches)).toBe(false);
  await newConversation(page, "atlas");
  await prompt(page).fill(`/goal ${SLOW}`);
  await page.getByRole("button", { name: "Send" }).click();
  const win = windowOf(page);
  await win.getByRole("button", { name: /^At most turns/ }).click();
  const bg = (loc: ReturnType<Page["locator"]>) => loc.evaluate((e) => getComputedStyle(e).backgroundColor);
  const rest = await bg(win.getByRole("radio", { name: "50 turns" }));
  const tapped = win.getByRole("radio", { name: "20 turns" });
  await tapped.tap();
  await page.mouse.move(0, 0);
  await page.waitForTimeout(400);
  const other = win.getByRole("radio", { name: "100 turns" });
  expect(await bg(other)).toBe(rest);
  await win.getByRole("radio", { name: "50 turns" }).tap();
  await page.waitForTimeout(400);
  expect(await bg(win.getByRole("radio", { name: "50 turns" }))).toBe(rest);
  // A key: tapped without acting (the click is swallowed), it keeps its colour of rest.
  const cancel = win.getByRole("button", { name: "Cancel" });
  const keyRest = await bg(cancel);
  await cancel.evaluate((e) => e.addEventListener("click", (ev) => ev.stopImmediatePropagation(), true));
  await cancel.tap();
  await page.waitForTimeout(400);
  expect(await bg(cancel)).toBe(keyRest);
  await cancel.evaluate((e) => (e as HTMLElement).blur());
  await win.getByRole("button", { name: "Start", exact: true }).tap();
  // The folded bar, on one line, its bars against the chevron.
  const goal = bar(page);
  const running = goal.getByRole("img", { name: "Running" });
  await expect(running).toBeVisible();
  const pill = goal.locator(".pill");
  const pillRest = await bg(pill);
  await pill.tap();
  await pill.tap();
  await page.waitForTimeout(400);
  expect(await bg(pill)).toBe(pillRest);
  const folded = await goal.boundingBox();
  expect(folded!.height).toBeLessThanOrEqual(42);
  const bars = (await running.boundingBox())!;
  const chevron = (await goal.locator(".up").boundingBox())!;
  expect(chevron.x - (bars.x + bars.width)).toBeLessThanOrEqual(10);
  expect(Math.abs(bars.y + bars.height / 2 - (chevron.y + chevron.height / 2))).toBeLessThanOrEqual(4);
  const line = await goal.evaluate((e) => ({ scroll: e.scrollWidth, client: e.clientWidth }));
  expect(line.scroll).toBeLessThanOrEqual(line.client);
  await goal.getByRole("button", { name: /Goal.*Turn 1/ }).tap();
  await goal.getByRole("button", { name: "Stop the goal" }).tap();
  await expect(card(page, "stopped")).toBeVisible();
});

// Captures of the real application for the check of the design, when asked for:
// GOAL_SHOTS=/path bun run e2e e2e/goal.spec.ts -g captures
test("captures of the design check", async ({ veloce, browsers }) => {
  const dir = process.env.GOAL_SHOTS;
  test.skip(!dir, "set GOAL_SHOTS to a folder");
  mkdirSync(dir!, { recursive: true });
  test.setTimeout(240_000);
  await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
  const page = await browsers.paired(DESKTOP);
  // The sizes and themes of the mock-up; the page is left as it was.
  const shot = async (name: string) => {
    for (const [size, view] of [
      ["phone", { width: 390, height: 780 }],
      ["desktop", { width: 1280, height: 800 }],
    ] as const) {
      await page.setViewportSize(view);
      for (const [mode, theme] of [
        ["dark", "nocturne"],
        ["light", "daylight"],
      ] as const) {
        await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
        // The keys fade between themes: wait, or they are caught half-way (grey on light).
        await page.waitForTimeout(400);
        await page.screenshot({ path: `${dir}/${name}-${size}-${mode}.png` });
      }
    }
    await page.setViewportSize({ width: 1280, height: 800 });
    await page.evaluate(() => (document.documentElement.dataset.theme = "nocturne"));
  };
  const unfold = (name: RegExp) => bar(page).getByRole("button", { name }).click();

  // A question waits (04), then the report (06).
  await newConversation(page, "atlas");
  await launch(page, ASKS);
  await expect(bar(page)).toContainText("Waiting for your answer");
  await shot("04-barre-attente-repliee");
  await unfold(/Goal.*Turn/);
  await shot("04-barre-attente-depliee");

  // The report to confirm (06).
  await prompt(page).fill(DONE);
  await send(page).click();
  await expect(card(page, "reported")).toBeVisible();
  await idle(page);
  await shot("06-rapporte");
  await card(page, "reported").getByRole("button", { name: "Goal reached" }).click();
  await expect(card(page, "done")).toBeVisible();
  await shot("06-rapporte-confirme");

  // Limits set: the nudges tell them (05), then a stop (07).
  await newConversation(page, "atlas");
  await prompt(page).fill(`/goal ${QUICK}`);
  await prompt(page).press("Enter");
  const win = windowOf(page);
  await win.getByRole("button", { name: /^Spending cap/ }).click();
  await win.getByRole("radio", { name: "$5" }).click();
  await win.getByRole("button", { name: /^At most time/ }).click();
  await win.getByRole("radio", { name: "2 h" }).click();
  await win.getByRole("button", { name: /^At most turns/ }).click();
  await shot("02-fenetre-lancer");
  await win.getByRole("button", { name: "Start", exact: true }).click();
  await expect(card(page, "stopped")).toBeVisible();
  await expect(page.locator("[data-nudge]")).toHaveCount(2);
  await idle(page);
  await shot("05-relances-et-arret");

  // The start, then the bar running, folded and open (01, 03).
  await newConversation(page, "atlas");
  await prompt(page).fill(`/goal ${SLOW}`);
  await shot("01-depart-direct");
  await prompt(page).press("Enter");
  await launchedWindow(page);
  await shot("03-barre-en-cours-repliee");
  await unfold(/Goal.*Turn/);
  await shot("03-barre-en-cours-depliee");

  // A restart pauses it (04), and the list shows the three (08).
  await veloce.stop();
  await veloce.start();
  await expect(bar(page)).toContainText("Paused");
  await shot("04-barre-pause-redemarrage");
  // A new one waits for an answer, next to the paused one and the stopped one.
  await newConversation(page, "atlas");
  await launch(page, ASKS);
  await expect(bar(page)).toContainText("Waiting for your answer");
  await page.goto("/");
  await expect(page.getByRole("listitem").filter({ hasText: "Goal paused" })).toBeVisible();
  await expect(page.getByRole("listitem").filter({ hasText: "Waiting for your answer" })).toBeVisible();
  await shot("08-liste");

});

async function launchedWindow(page: Page) {
  const win = windowOf(page);
  await expect(win).toBeVisible();
  await win.getByRole("button", { name: "Start", exact: true }).click();
  await expect(win).toHaveCount(0);
  await expect(bar(page).getByRole("img", { name: "Running" })).toBeVisible();
}

for (const [device, options] of [["desktop", DESKTOP], ["phone", PHONE]] as const) {
  test(`${device}: the files of a /goal message leave with the objective`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas", "yolo", TOOLS) });
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    const file = (name: string) => ({ name, mimeType: "text/plain", buffer: Buffer.from(name) });
    const written = page.locator("form:has([data-composer])").getByRole("list", { name: "Attached files" });
    await page.locator("form input[type=file]").setInputFiles([file("one.txt"), file("two.txt")]);
    await expect(written.getByRole("listitem")).toHaveCount(2);
    await prompt(page).fill(`/goal ${QUICK}`);
    await page.getByRole("button", { name: "Send", exact: true }).click();

    // The window lists them; one is removed, another chosen, one more pasted.
    const win = windowOf(page);
    const listed = win.getByRole("list", { name: "Attached files" });
    await expect(listed).toContainText("one.txt");
    await listed.getByRole("listitem").filter({ hasText: "two.txt" }).getByRole("button").click();
    const chooser = page.waitForEvent("filechooser");
    await win.getByRole("button", { name: "Attach files" }).click();
    await (await chooser).setFiles([file("three.txt")]);
    await expect(win).toBeVisible();
    await win.evaluate((dialog) => {
      const data = new DataTransfer();
      data.items.add(new File(["four"], "four.txt", { type: "text/plain" }));
      dialog.dispatchEvent(new ClipboardEvent("paste", { bubbles: true, cancelable: true, clipboardData: data }));
    });
    await expect(listed.getByRole("listitem")).toHaveCount(3);
    const box = (await listed.boundingBox())!;
    expect(box.x + box.width).toBeLessThanOrEqual(options.viewport!.width);
    await page.screenshot({ path: `test-results/goal-files-${device}.png` });

    // Cancelled, nothing is lost.
    await win.getByRole("button", { name: "Cancel" }).click();
    await expect(written.getByRole("listitem")).toHaveCount(3);
    await prompt(page).press("Enter");
    if (device === "phone") await page.getByRole("button", { name: "Send", exact: true }).click();
    await win.getByRole("button", { name: "Start", exact: true }).click();
    await expect(win).toHaveCount(0);
    await expect(written).toHaveCount(0);

    // In the thread, after a reload too.
    const thread = page.locator(".scroll");
    for (const again of [false, true]) {
      if (again) await page.reload();
      for (const name of ["one.txt", "three.txt", "four.txt"]) await expect(thread.getByText(name).first()).toBeVisible();
      await expect(thread.getByText("two.txt")).toHaveCount(0);
    }
  });
}
