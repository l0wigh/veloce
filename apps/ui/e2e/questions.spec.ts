// `ask_user`: the bot asks a series, its turn ends, the human answers in a card
// (or writes instead). A bot that only calls the tools it is told to (the mock
// provider). Waits for states, never for a fixed time.
import { mkdirSync } from "node:fs";
import type { Page } from "@playwright/test";
import { newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const series = (questions: object[]) => `!call ask_user ${JSON.stringify({ questions })}`;

const FORMAT = {
  title: "Which format?",
  header: "Format",
  kind: "single",
  context: "The script reads `export.yaml`.",
  options: [
    { label: "CSV", description: "Opens in Excel.", preview: "```csv\ndate;client;total\n2026-12-01;ACME;1200\n```" },
    { label: "JSON", description: "For scripts." },
    { label: "XLSX" },
  ],
  recommended: "CSV",
};
const COLUMNS = {
  title: "Which columns?",
  header: "Columns",
  kind: "multi",
  options: ["date", "client", "total"],
  min: 1,
  max: 2,
};
const LINES = { title: "How many lines per page?", header: "Lines", kind: "number", min: 10, max: 500, unit: "lines", default: 50 };
const THREE = series([FORMAT, COLUMNS, LINES]);

const OPTIONAL = series([
  { title: "Which folder?", header: "Folder", kind: "single", optional: true, options: ["./out", "./archive"] },
  { title: "Overwrite?", header: "Overwrite", kind: "confirm", optional: true, recommended: "no" },
  { title: "A message for the mail?", header: "Message", kind: "text", optional: true },
]);

/** The card that waits, and the buttons of its foot. */
const waiting = (page: Page) => page.locator('[data-series="pending"]');
const key = (page: Page, name: string) => waiting(page).getByRole("button", { name, exact: true });
const next = (page: Page) => key(page, "Next");
const summary = (page: Page) => key(page, "Summary");
const sendKey = (page: Page) => waiting(page).getByRole("button", { name: "Send", exact: true });
const answers = (page: Page) => page.locator("[data-answers]");
/** The turn is over: the send key of the prompt is back. */
const idle = (page: Page) => expect(page.locator("form").getByRole("button", { name: "Send", exact: true })).toBeVisible();
const radio = (page: Page, name: string | RegExp) => waiting(page).getByRole("radio", { name });
const box = (page: Page, name: string | RegExp) => waiting(page).getByRole("checkbox", { name });

/** The three questions, answered the way the first test does. */
async function answerThree(page: Page) {
  await radio(page, /^JSON/).check();
  await next(page).click();
  await box(page, /^date/).check();
  await next(page).click();
  await summary(page).click();
}

test("a series is answered in the card, and shown folded with a compact answer", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(page, "atlas", THREE);

  // The card, not a tool call.
  const first = waiting(page);
  await expect(first.getByRole("heading", { name: "Which format?" })).toBeVisible();
  await expect(page.getByText("Use the tool ask_user")).toHaveCount(0);
  await expect(first.getByText("1 / 3")).toBeVisible();
  await expect(first.getByText("Recommended")).toBeVisible();
  // The recommended one is highlighted, never chosen.
  await expect(first.getByRole("radio", { checked: true })).toHaveCount(0);
  await expect(next(page)).toBeDisabled();
  await idle(page);

  // The preview of the hovered option, at the side (the card is wide).
  await radio(page, /^CSV/).hover();
  await expect(first.getByLabel("Preview")).toContainText("date;client;total");
  await radio(page, /^JSON/).check();
  await expect(first.getByLabel("Preview")).toContainText("Hover or choose");
  await expect(next(page)).toBeEnabled();
  await next(page).click();

  // Multiple: too many is an error, and the key stays off.
  await expect(first.getByRole("heading", { name: "Which columns?" })).toBeVisible();
  await expect(first.getByText("2 / 3")).toBeVisible();
  await expect(first.getByRole("checkbox", { checked: true })).toHaveCount(0);
  await expect(next(page)).toBeDisabled();
  for (const name of [/^date/, /^client/, /^total/]) await box(page, name).check();
  await expect(first.getByRole("alert")).toContainText("Too many choices: 2 at most, you checked 3. Uncheck 1.");
  await expect(next(page)).toBeDisabled();
  await box(page, /^total/).uncheck();
  await expect(first.getByRole("alert")).toHaveCount(0);
  await expect(first.getByText("2 checked")).toBeVisible();
  await next(page).click();

  // A number: the default, then out of the bounds.
  const lines = first.getByRole("textbox", { name: "How many lines per page?" });
  await expect(lines).toHaveValue("50");
  await expect(first.getByText("lines", { exact: true })).toBeVisible();
  await lines.fill("800");
  await expect(first.getByRole("alert")).toContainText("Between 10 and 500 lines.");
  await expect(summary(page)).toBeDisabled();
  await lines.fill("abc");
  await expect(first.getByRole("alert")).toContainText("Write a number.");
  await lines.fill("120,5");
  await expect(first.getByRole("alert")).toHaveCount(0);
  await summary(page).click();

  // The summary, one row each; "Edit" goes back to the question, the choice kept.
  await expect(first.getByRole("heading", { name: /Check your answers before sending them to atlas/ })).toBeVisible();
  await expect(first.getByText("120.5 lines")).toBeVisible();
  await expect(first.getByText("date, client")).toBeVisible();
  await first.getByRole("button", { name: /Edit : Format/ }).click();
  await expect(radio(page, /^JSON/)).toBeChecked();
  await next(page).click();
  await next(page).click();
  await summary(page).click();

  await sendKey(page).click();
  // Answered: folded on a line, the compact answer in the thread.
  await expect(waiting(page)).toHaveCount(0);
  const folded = page.getByText("Answered", { exact: true });
  await expect(folded).toBeVisible();
  await expect(page.locator("details", { hasText: "Answered" })).toContainText("Format : JSON · Columns : date, client · Lines : 120.5 lines");
  await expect(answers(page)).toContainText("Answers to the questions of atlas");
  await expect(answers(page).getByText("120.5 lines")).toBeVisible();
  // What the model reads is not drawn as a message.
  await expect(page.getByText("Answers to your questions:")).toHaveCount(0);
  // It opens, read only.
  await folded.click();
  await expect(page.locator("[data-series=answered]").getByText("Which columns?")).toBeVisible();
  await expect(page.locator("[data-series=answered]").getByRole("button")).toHaveCount(0);
  // The bot went on.
  await idle(page);

  // From the history.
  await page.reload();
  await expect(page.getByText("Answered", { exact: true })).toBeVisible();
  await expect(answers(page)).toContainText("date, client");
  await expect(waiting(page)).toHaveCount(0);
});

test("decide for me and skip, then the summary says so", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(page, "atlas", OPTIONAL);
  const card = waiting(page);
  await expect(card.getByRole("heading", { name: "Which folder?" })).toBeVisible();
  await expect(card.getByText("Optional")).toBeVisible();
  await expect(next(page)).toBeDisabled();

  // "Decide for me" is always there, and is enough.
  await key(page, "Decide for me").click();
  await expect(card.getByText("atlas will choose for you.")).toBeVisible();
  await expect(next(page)).toBeEnabled();
  // Chosen again: back to a choice to make.
  await key(page, "Decide for me").click();
  await expect(next(page)).toBeDisabled();
  await key(page, "Decide for me").click();
  await next(page).click();

  // Skip: only for an optional question.
  await expect(card.getByRole("heading", { name: "Overwrite?" })).toBeVisible();
  await expect(card.getByText("Recommended")).toBeVisible();
  await expect(card.getByRole("radio", { checked: true })).toHaveCount(0);
  await key(page, "Skip").click();
  await expect(card.getByText("Question skipped: atlas will go on without this answer.")).toBeVisible();
  await next(page).click();

  // An optional text left empty is a question skipped.
  await expect(card.getByRole("heading", { name: "A message for the mail?" })).toBeVisible();
  await expect(summary(page)).toBeEnabled();
  await summary(page).click();
  await expect(card.getByText("Decide for me", { exact: true })).toBeVisible();
  await expect(card.getByText("Skipped", { exact: true })).toHaveCount(2);
  await sendKey(page).click();

  await expect(waiting(page)).toHaveCount(0);
  await expect(page.locator("details", { hasText: "Answered" })).toContainText("Folder : decide for me · Overwrite : skipped · Message : skipped");
  await expect(answers(page).getByText("Skipped", { exact: true })).toHaveCount(2);
  await idle(page);
});

test("a required question cannot be skipped, and a free answer counts as a choice", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(page, "atlas", series([FORMAT]));
  const card = waiting(page);
  await expect(card.getByRole("heading", { name: "Which format?" })).toBeVisible();
  await expect(key(page, "Skip")).toHaveCount(0);
  await expect(key(page, "Decide for me")).toBeVisible();
  // The free answer chosen but empty: no answer yet.
  await radio(page, "Other…").check();
  await expect(sendKey(page)).toBeDisabled();
  await card.getByRole("textbox", { name: "Say what you mean" }).fill("YAML");
  await expect(sendKey(page)).toBeEnabled();
  await sendKey(page).click();
  await expect(answers(page).getByText("YAML")).toBeVisible();
  await idle(page);
});

test("the keys: digits choose, Enter goes on, nothing happens in a field, Escape goes back to the prompt", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ atlas: bot("atlas", "yolo") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(
    page,
    "atlas",
    series([
      { title: "Which format?", kind: "single", options: ["CSV", "JSON", "XLSX"] },
      { title: "Anything to add?", kind: "text", long: true },
    ]),
  );
  const card = waiting(page);
  await expect(card).toBeVisible();
  await idle(page);
  // The card took the focus when it appeared.
  await expect(card).toBeFocused();
  await page.keyboard.press("2");
  await expect(radio(page, "JSON")).toBeChecked();
  await page.keyboard.press("4");
  await expect(radio(page, "Other…")).toBeChecked();
  await page.keyboard.press("1");
  await expect(radio(page, "CSV")).toBeChecked();
  await page.keyboard.press("Enter");
  const area = card.getByRole("textbox", { name: "Your answer" });
  await expect(area).toBeVisible();
  await area.click();
  // In a field the keys are letters: no choice, no step.
  await page.keyboard.type("12");
  await expect(area).toHaveValue("12");
  await page.keyboard.press("Enter");
  await expect(area).toHaveValue("12\n");
  await expect(card.getByText("2 / 2")).toBeVisible();
  // Escape: the focus goes back to the prompt.
  await page.keyboard.press("Escape");
  await expect(page.getByRole("textbox", { name: "Message atlas" })).toBeFocused();
});

test("a message written instead leaves the series without an answer", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(page, "atlas", THREE);
  await expect(waiting(page)).toBeVisible();
  await idle(page);
  await say(page, "atlas", "Just use JSON, one file per month.");
  await expect(waiting(page)).toHaveCount(0);
  const frozen = page.locator("details", { hasText: "No answer" });
  await expect(frozen).toBeVisible();
  await expect(frozen).toContainText("3 questions · Format, Columns, Lines");
  // Closed by default; read only once opened.
  await expect(page.locator("[data-series=unanswered]")).toBeHidden();
  await frozen.getByText("No answer").click();
  await expect(page.locator("[data-series=unanswered]")).toContainText("Which columns?");
  await expect(page.locator("[data-series=unanswered]")).toContainText("You wrote a message instead.");
  await expect(page.locator("[data-series=unanswered]").getByRole("button")).toHaveCount(0);
  await idle(page);
  // The message of the human is a normal bubble.
  await expect(page.getByText("Just use JSON, one file per month.").first()).toBeVisible();
  await page.reload();
  await expect(page.locator("details", { hasText: "No answer" })).toBeVisible();
  await expect(waiting(page)).toHaveCount(0);
});

test("F5 during a series: the card is back and still answers", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await say(page, "atlas", THREE);
  await expect(waiting(page)).toBeVisible();
  await idle(page);
  await radio(page, /^XLSX/).check();
  await page.reload();
  await expect(waiting(page).getByRole("heading", { name: "Which format?" })).toBeVisible();
  await expect(page.getByText("Use the tool ask_user")).toHaveCount(0);
  // Usable: the whole series, then the send.
  await answerThree(page);
  await expect(waiting(page).getByText("JSON", { exact: true })).toBeVisible();
  await sendKey(page).click();
  await expect(page.getByText("Answered", { exact: true })).toBeVisible();
  await expect(answers(page)).toContainText("JSON");
  await idle(page);
});

test("two pages: the other one sees it answered and cannot send, the list shows the wait", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo") });
  const one = await browsers.paired(DESKTOP);
  await newConversation(one, "atlas");
  const url = one.url();
  const two = await browsers.paired(DESKTOP);
  await two.goto(url);
  const list = await browsers.paired(DESKTOP);
  await list.goto("/");
  await expect(list.getByText("Waiting for your answer")).toHaveCount(0);

  await say(one, "atlas", series([FORMAT, COLUMNS]));
  await expect(waiting(one)).toBeVisible();
  // The list says it, then the other page has the card too.
  await expect(list.getByText("Waiting for your answer")).toBeVisible();
  await expect(list.getByText("atlas has questions for you.")).toBeVisible();
  await expect(waiting(two)).toBeVisible();
  await idle(one);

  await radio(one, /^CSV/).check();
  await next(one).click();
  await box(one, /^date/).check();
  await summary(one).click();
  await sendKey(one).click();
  await expect(waiting(one)).toHaveCount(0);

  // Same on the other page, without a reload, and the bubble.
  await expect(waiting(two)).toHaveCount(0);
  await expect(two.getByText("Answered", { exact: true })).toBeVisible();
  await expect(answers(two)).toContainText("CSV");
  await expect(answers(two)).toContainText("date");
  // The wait is gone from the list.
  await expect(list.getByText("Waiting for your answer")).toHaveCount(0);
  await expect(list.getByText("atlas has questions for you.")).toHaveCount(0);
});

for (const [device, options] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`one question at a time, no overflow, targets of 40px (${device})`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas", "yolo") });
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    await say(page, "atlas", THREE);
    await expect(waiting(page)).toBeVisible();
    await idle(page);
    const phone = device === "phone";
    const check = async () => {
      const out = await page.evaluate(() => {
        const card = document.querySelector('[data-series="pending"]')!;
        const small = [...card.querySelectorAll("button, input, label.opt-row")]
          .filter((e) => (e as HTMLElement).offsetParent !== null)
          .map((e) => {
            const r = e.getBoundingClientRect();
            // A small key answers over 40px around its middle (its invisible ::after).
            let tap = r.height;
            if (e.tagName === "BUTTON" && r.height < 40) {
              e.scrollIntoView({ block: "center" });
              const q = e.getBoundingClientRect();
              const hit = (d: number) => e.contains(document.elementFromPoint(q.x + q.width / 2, q.y + q.height / 2 + d));
              if (hit(-19.5) && hit(19.5)) tap = 40;
            }
            return { name: (e.textContent || e.getAttribute("aria-label") || "").trim().slice(0, 20), h: tap, tag: e.tagName };
          })
          // A checkbox is the visible part of its row, which is the target.
          .filter((x) => x.tag !== "INPUT" && x.h < 30);
        return {
          page: document.documentElement.scrollWidth,
          card: card.getBoundingClientRect().right,
          wide: [...card.querySelectorAll("*")].filter((e) => e.scrollWidth > e.clientWidth + 1 && !e.closest(".scroll-x, pre")).length,
          small,
        };
      });
      expect(out.page).toBeLessThanOrEqual(options.viewport!.width);
      expect(out.card).toBeLessThanOrEqual(options.viewport!.width);
      expect(out.wide).toBe(0);
      expect(out.small).toEqual([]);
    };
    await check();
    // Only one question on the screen, whatever the size.
    await expect(waiting(page).getByRole("heading")).toHaveCount(1);
    await radio(page, /^CSV/).check();
    if (phone) {
      // Narrow card: the preview opens under the choice, not at the side.
      await expect(waiting(page).locator(".opt-prev")).toContainText("date;client;total");
      await expect(waiting(page).getByLabel("Preview")).toBeHidden();
    }
    await check();
    const target = await radio(page, /^JSON/).evaluate((e) => e.closest("label")!.getBoundingClientRect().height);
    expect(target).toBeGreaterThanOrEqual(40);
    await next(page).click();
    await check();
    await box(page, /^date/).check();
    await next(page).click();
    await check();
    await summary(page).click();
    await check();
  });
}

// Captures of the real application for the check of the design, when asked for:
// QUESTION_SHOTS=/path bun run e2e e2e/questions.spec.ts -g captures
test("captures of the design check", async ({ veloce, browsers }) => {
  const dir = process.env.QUESTION_SHOTS;
  test.skip(!dir, "set QUESTION_SHOTS to a folder");
  mkdirSync(dir!, { recursive: true });
  test.setTimeout(120_000);
  await veloce.install({ atlas: bot("atlas", "yolo") });
  const page = await browsers.paired(DESKTOP);
  const theme = (name: "nocturne" | "daylight") =>
    page.evaluate((t) => (document.documentElement.dataset.theme = t), name);
  const shot = async (name: string, size: "desktop" | "phone", mode: "dark" | "light") => {
    await page.setViewportSize(size === "desktop" ? { width: 1280, height: 800 } : { width: 390, height: 780 });
    await theme(mode === "dark" ? "nocturne" : "daylight");
    await page.screenshot({ path: `${dir}/${name}-${size}-${mode}.png` });
  };
  await newConversation(page, "atlas");

  await say(page, "atlas", THREE);
  await expect(waiting(page)).toBeVisible();
  await idle(page);
  await radio(page, /^JSON/).check();
  await radio(page, /^CSV/).hover();
  await shot("single", "desktop", "dark");

  await next(page).click();
  await box(page, /^client/).check();
  await shot("multi", "phone", "light");

  await box(page, /^date/).check();
  await next(page).click();
  await summary(page).click();
  await expect(page.getByRole("heading", { name: /Check your answers/ })).toBeVisible();
  await shot("recap", "desktop", "light");

  await sendKey(page).click();
  await expect(page.getByText("Answered", { exact: true })).toBeVisible();
  await idle(page);
  await shot("answered", "desktop", "dark");

  // A second conversation that waits, and the list on the phone.
  await newConversation(page, "atlas");
  await say(page, "atlas", series([FORMAT]));
  await expect(waiting(page)).toBeVisible();
  await idle(page);
  await page.goto("/");
  await expect(page.getByText("Waiting for your answer")).toBeVisible();
  await shot("list", "phone", "dark");
});
