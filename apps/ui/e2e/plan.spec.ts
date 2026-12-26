// Plan mode, from the key to "Plan done", with a bot that only calls the tools
// it is told to (the mock provider). Desktop and phone, dark and light.
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import { newConversation, say } from "./helpers";
import { tappable, token } from "./mockup";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const SHOTS = "/var/tmp/orion-shot";
const THEMES = [
  ["dark", "nocturne"],
  ["light", "daylight"],
] as const;
const theme = (page: Page, name: string) =>
  page.evaluate((t) => (document.documentElement.dataset.theme = t), name);

/** A plan with what is wide: a table, a long line of code, a path with no space. */
const WIDE = "/very/long/path/with/no/space/at/all/".repeat(6) + "file.rs";
const plan = (title: string, goal: string) =>
  JSON.stringify({
    title,
    plan: [
      "## Goal",
      goal,
      "",
      "## Changes",
      "- `admin.rs`: add the export",
      `- ${WIDE}`,
      "",
      "| file | change | check |",
      "| --- | --- | --- |",
      `| ${WIDE} | a very long cell that does not fit a phone, so it must scroll inside the card | cargo test |`,
      "",
      "```rust",
      "fn export() { /* " + "a long line of code ".repeat(12) + "*/ }",
      "```",
    ].join("\n"),
  });
const propose = (title: string, goal = "Export the conversations as CSV.") =>
  `!call present_plan ${plan(title, goal)}`;
const report = `!call plan_done ${JSON.stringify({ report: "- Export added: done\n- Separator `;`: done\n- Docs: not done" })}`;

/** The mode is read from the card border; the placeholder stays unchanged. */
const mode = async (page: Page, on: boolean) => {
  await expect(page.locator("form.prompt-shell.is-plan")).toHaveCount(on ? 1 : 0);
  await expect(page.getByRole("textbox", { name: "Message atlas" })).toHaveAttribute(
    "placeholder",
    "Write a message…",
  );
};
const plusMenu = async (page: Page) => {
  await page.getByRole("button", { name: "Add", exact: true }).click();
  return page.getByRole("menuitemcheckbox", { name: "Plan mode" });
};
const approve = (page: Page) => page.getByRole("button", { name: "Approve and run" });
const finish = (page: Page) => page.getByRole("button", { name: "Plan done" });
const card = (page: Page, kind: "plan" | "report") => page.locator(`[data-plan="${kind}"]`);
/** The turn is over: the send key is back and no reply is under way. */
const idle = (page: Page) => expect(page.getByRole("button", { name: "Send" })).toBeVisible();

const size = (el: Locator) =>
  el.evaluate((node) => {
    const r = node.getBoundingClientRect();
    const css = getComputedStyle(node);
    const tap = getComputedStyle(node, "::after");
    return {
      x: r.x,
      right: r.right,
      width: r.width,
      height: r.height,
      radius: css.borderTopLeftRadius,
      tap: tap.height,
    };
  });

/** Nothing sticks out of the page, of the card, or of the prompt. */
async function noOverflow(page: Page, width: number) {
  const out = await page.evaluate(() => {
    const wide = (el: Element) => el.scrollWidth > el.clientWidth + 1;
    return {
      page: document.documentElement.scrollWidth,
      prompt: wide(document.querySelector("form")!),
      cards: [...document.querySelectorAll("[data-plan]")].map((c) => {
        const r = c.getBoundingClientRect();
        return {
          right: r.right,
          // What may scroll does so inside `.scroll-x`; the rest must fit.
          loose: [...c.querySelectorAll("header, header *, p, li, h2, strong")].filter((e) => wide(e)).length,
        };
      }),
    };
  });
  expect(out.page).toBeLessThanOrEqual(width);
  expect(out.prompt).toBe(false);
  for (const c of out.cards) {
    expect(c.right).toBeLessThanOrEqual(width - 15);
    expect(c.loose).toBe(0);
  }
}

for (const [device, options] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`plan mode from the key to "Plan done" (${device})`, async ({ veloce, browsers }) => {
    mkdirSync(SHOTS, { recursive: true });
    await veloce.install({ atlas: bot("atlas", "yolo", `["read", "write", "edit"]`) });
    mkdirSync(join(veloce.home, "veloce-work"), { recursive: true });
    const page = await browsers.paired(options);
    const width = options.viewport!.width;
    await newConversation(page, "atlas");

    // At rest: the usual placeholder, no class.
    await mode(page, false);
    // The row of the prompt holds on one line, without overflow.
    const capsule = await size(page.locator(".capsule"));
    const send = await size(page.getByRole("button", { name: "Send" }));
    const expectedSend = width < 800 ? 36 : 34;
    expect(send.height).toBe(expectedSend);
    expect(capsule.height).toBe(expectedSend - 2);
    await noOverflow(page, width);

    // /plan turns the mode on, then sends the rest.
    await say(page, "atlas", `/plan ${propose("Export CSV")}`);
    await mode(page, true);
    const first = card(page, "plan");
    await expect(first.getByText("Export CSV", { exact: true })).toBeVisible();
    await expect(first.getByText("v1", { exact: true })).toBeVisible();
    await expect(first.getByText(".veloce/plans/")).toBeVisible();
    await expect(first.getByRole("heading", { name: "Goal" })).toBeVisible();
    await expect(approve(page)).toBeVisible();
    await idle(page);
    // The message of the human is what follows the command.
    await expect(page.getByText("/plan !call", { exact: false })).toHaveCount(0);
    await noOverflow(page, width);

    // Measures: the selected key, the keys under the card.
    const radius = await token(page, "var(--radius-sm)", "border-top-left-radius");
    const button = await size(approve(page));
    expect(button.height).toBeGreaterThanOrEqual(28);
    expect(button.radius).toBe(radius);
    expect(await tappable(approve(page))).toBe(true);
    const copy = await size(card(page, "plan").locator("..").getByRole("button", { name: "Copy" }).last());
    const key = await token(page, "var(--key-icon)", "width");
    expect(`${copy.width}px`).toBe(key);
    expect(`${copy.height}px`).toBe(key);
    expect(await tappable(card(page, "plan").locator("..").getByRole("button", { name: "Copy" }).last())).toBe(true);
    for (const [name, value] of THEMES) {
      await theme(page, value);
      await approve(page).scrollIntoViewIfNeeded();
      await page.screenshot({ path: `${SHOTS}/plan-${device}-${name}.png` });
    }
    await theme(page, "nocturne");

    // F5: everything stays.
    await page.reload();
    await mode(page, true);
    await expect(first.getByText("Export CSV", { exact: true })).toBeVisible();
    await expect(first.getByText(".veloce/plans/")).toBeVisible();
    await expect(approve(page)).toBeVisible();

    // A correction: v2. The old card folds on one line, one approval only.
    await say(page, "atlas", propose("Export CSV, with a semicolon", "Separator `;`, no header."));
    await expect(page.getByText("Replaced by v1").or(page.getByText("Replaced by v2"))).toBeVisible();
    await expect(page.getByText("Replaced by v2")).toBeVisible();
    await expect(approve(page)).toHaveCount(1);
    await expect(page.locator("[data-plan='plan']")).toHaveCount(1);
    await expect(card(page, "plan").getByText("v2", { exact: true })).toBeVisible();
    // The folded one opens on a click.
    await page.getByText("Replaced by v2").click();
    await expect(page.getByText("Export the conversations as CSV.", { exact: true })).toBeVisible();
    await mode(page, true);
    await noOverflow(page, width);

    // Approve: the mode goes off, the message is sent as the human's.
    await idle(page);
    await approve(page).click();
    await mode(page, false);
    await expect(page.getByText(/Plan approved: carry it out \(.*\.veloce\/plans\/.*\.md\)\./).first()).toBeVisible();
    await idle(page);
    await expect(approve(page)).toHaveCount(0);
    await expect(card(page, "plan").getByText("Approved", { exact: true })).toBeVisible();
    await page.reload();
    await mode(page, false);
    await expect(card(page, "plan").getByText("Approved", { exact: true })).toBeVisible();
    await expect(approve(page)).toHaveCount(0);

    // The bot reports: a card, and the key to close under the last one only.
    await say(page, "atlas", report);
    const bilan = card(page, "report");
    await expect(bilan.getByText("Plan report", { exact: true })).toBeVisible();
    await expect(bilan.getByText("Docs: not done")).toBeVisible();
    await expect(finish(page)).toBeVisible();
    await idle(page);
    const done = await size(finish(page));
    expect(done.height).toBeGreaterThanOrEqual(28);
    expect(done.radius).toBe(radius);
    expect(await tappable(finish(page))).toBe(true);
    await noOverflow(page, width);
    await page.reload();
    await expect(finish(page)).toBeVisible();

    await finish(page).click();
    await expect(finish(page)).toHaveCount(0);
    await expect(card(page, "plan").getByText("Done", { exact: true })).toBeVisible();
    await page.reload();
    await expect(card(page, "plan").getByText("Done", { exact: true })).toBeVisible();
    await expect(finish(page)).toHaveCount(0);
    await expect(approve(page)).toHaveCount(0);
    await mode(page, false);
  });
}

test("/plan alone turns the mode on and sends nothing; the key turns it off", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
  mkdirSync(join(veloce.home, "veloce-work"), { recursive: true });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  const field = page.getByRole("textbox", { name: "Message atlas" });
  await field.fill("/");
  // First of the list, drawn as the skills are.
  const rows = page.getByRole("option");
  await expect(rows.first()).toContainText("plan");
  await expect(rows.first()).toContainText("Plan mode");
  await field.fill("/pl");
  await expect(rows).toHaveCount(1);
  await field.press("Enter");
  await expect(field).toHaveValue("/plan ");
  await field.press("Enter");
  await mode(page, true);
  await expect(field).toHaveValue("");
  // Nothing was sent.
  await expect(page.getByText("Ready to help")).toBeVisible();
  // The + menu shows the tick and turns it off (and closes).
  const first = await plusMenu(page);
  await expect(first).toHaveAttribute("aria-checked", "true");
  await first.click();
  await mode(page, false);
  // And on again.
  await (await plusMenu(page)).click();
  await mode(page, true);
  await expect(page.getByRole("menuitemcheckbox")).toHaveCount(0);
  const item = await plusMenu(page);
  await expect(item).toHaveAttribute("aria-checked", "true");
  await item.click();
  await mode(page, false);
  const off = await plusMenu(page);
  await expect(off).toHaveAttribute("aria-checked", "false");
  await page.keyboard.press("Escape");
  // `/plan` alone switches: on, then off again.
  await field.fill("/plan");
  await field.press("Escape");
  await field.press("Enter");
  await mode(page, true);
  await field.fill("/plan");
  await field.press("Escape");
  await field.press("Enter");
  await mode(page, false);
  await expect(field).toHaveValue("");
  await page.reload();
  await mode(page, false);
  await (await plusMenu(page)).click();
  await page.reload();
  await mode(page, true);
});

for (const [device, options] of [
  ["desktop", { ...DESKTOP, viewport: { width: 1280, height: 800 } }],
  ["phone", { ...PHONE, viewport: { width: 390, height: 780 } }],
] as const) {
  test(`plan mode shown by the focus and the card border (${device})`, async ({ veloce, browsers }, info) => {
    await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
    mkdirSync(join(veloce.home, "veloce-work"), { recursive: true });
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    await say(page, "atlas", "Hello, can you look at the export code?");
    await say(page, "atlas", "And tell me what you would change.");
    await idle(page);
    const field = page.getByRole("textbox", { name: "Message atlas" });
    const shot = (name: string) => page.screenshot({ path: info.outputPath(`${device}-${name}.png`), fullPage: false });

    // The focus is in the field: the filet is green, then violet in plan mode.
    await field.focus();
    await mode(page, false);
    await shot("off");
    await (await plusMenu(page)).click();
    await mode(page, true);
    await field.focus();
    await shot("on-empty");
    await field.fill("Rewrite the CSV export so it keeps the order of the columns.");
    await shot("on-typing");
    await page.getByRole("button", { name: "Add", exact: true }).click();
    await expect(page.getByRole("menuitemcheckbox", { name: "Plan mode" })).toHaveAttribute("aria-checked", "true");
    await shot("menu");
  });
}
