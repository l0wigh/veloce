// Copilot mode in the interface, with a bot that only calls the tools it is told
// to (the mock provider): the menu, the command, the label above the field. The
// last group needs the engine, which keeps copilot, plan and goal apart.
import { mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { fakeVoice, writeMicrophone } from "./fake-voice";
import { newConversation, say } from "./helpers";
import { tappable, token } from "./mockup";
import { bot, DESKTOP, expect, MOCK, PHONE, test, type Veloce } from "./veloce";

// A call needs a microphone: Chromium's fake one, which hears a file.
const microphone = join(tmpdir(), `veloce-e2e-copilot-mic-${process.pid}.wav`);
writeMicrophone(microphone);
test.use({
  launchOptions: {
    args: [
      "--use-fake-ui-for-media-stream",
      "--use-fake-device-for-media-stream",
      `--use-file-for-fake-audio-capture=${microphone}`,
      "--autoplay-policy=user-gesture-required",
    ],
  },
});

const SHOTS = "/var/tmp/orion-shot";
const THEMES = [
  ["dark", "nocturne"],
  ["light", "daylight"],
] as const;
const theme = (page: Page, name: string) =>
  page.evaluate((t) => (document.documentElement.dataset.theme = t), name);

const HINT = "Copilot mode: you lead, the bot does what you ask, nothing more…";
const SLOW = `!call shell ${JSON.stringify({ command: "sleep 30" })}`;

const field = (page: Page) => page.getByRole("textbox", { name: "Message atlas" });
const label = (page: Page) => page.getByRole("button", { name: "Copilot mode on: turn it off" });
const shell = (page: Page) => page.locator("form.prompt-shell");
const add = (page: Page) => page.getByRole("button", { name: "Add", exact: true });
const item = (page: Page, name: "Copilot mode" | "Plan mode") => page.getByRole("menuitemcheckbox", { name });
const choose = async (page: Page, name: "Copilot mode" | "Plan mode") => {
  await add(page).click();
  await item(page, name).click();
};

/** On: the label, the frame and the words of the field. Off: none of them. */
async function mode(page: Page, on: boolean) {
  await expect(label(page)).toHaveCount(on ? 1 : 0);
  await expect(page.locator("form.prompt-shell.is-copilot")).toHaveCount(on ? 1 : 0);
  await expect(field(page)).toHaveAttribute("placeholder", on ? HINT : "Write a message…");
}

async function start(veloce: Veloce, config = MOCK) {
  await veloce.install({ atlas: bot("atlas", "yolo", `["read", "write", "shell"]`) }, config);
  mkdirSync(join(veloce.home, "veloce-work"), { recursive: true });
}

test("/copilot: listed, alone it switches and sends nothing, with a text it turns on and sends", async ({
  veloce,
  browsers,
}) => {
  await start(veloce);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await mode(page, false);

  await field(page).fill("/");
  const rows = page.getByRole("option");
  await expect(rows.nth(0)).toContainText("plan");
  await expect(rows.nth(1)).toContainText("copilot");
  await expect(rows.nth(1)).toContainText("Copilot mode");
  await field(page).fill("/co");
  await expect(rows).toHaveCount(1);
  await field(page).press("Enter");
  await expect(field(page)).toHaveValue("/copilot ");
  await field(page).press("Enter");
  await mode(page, true);
  await expect(field(page)).toHaveValue("");
  await expect(page.getByText("Ready to help")).toBeVisible();

  // Alone again: off.
  await field(page).fill("/copilot");
  await field(page).press("Escape");
  await field(page).press("Enter");
  await mode(page, false);
  await expect(page.getByText("Ready to help")).toBeVisible();

  // With a text: on, and only what follows is sent. A second one leaves it on.
  await say(page, "atlas", "/copilot add a login field");
  await mode(page, true);
  await expect(page.getByRole("paragraph").filter({ hasText: /^add a login field$/ })).toBeVisible();
  await say(page, "atlas", "/copilot and its label");
  await expect(page.getByRole("paragraph").filter({ hasText: /^and its label$/ })).toBeVisible();
  await expect(page.getByText("/copilot", { exact: false })).toHaveCount(0);
  await mode(page, true);
});

test("the + menu ticks it, it stays after a reload, the label stays while writing and turns it off", async ({
  veloce,
  browsers,
}) => {
  mkdirSync(SHOTS, { recursive: true });
  await start(veloce);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");

  await add(page).click();
  // Under plan mode.
  await expect(page.getByRole("menuitemcheckbox")).toHaveText(["Plan mode", "Copilot mode"]);
  await expect(item(page, "Copilot mode")).toHaveAttribute("aria-checked", "false");
  await item(page, "Copilot mode").click();
  await mode(page, true);
  await add(page).click();
  await expect(item(page, "Copilot mode")).toHaveAttribute("aria-checked", "true");
  await item(page, "Copilot mode").click();
  await mode(page, false);
  await choose(page, "Copilot mode");
  await mode(page, true);

  await page.reload();
  await mode(page, true);

  await field(page).fill("something\nwritten on\nthree lines");
  await expect(label(page)).toBeVisible();
  await expect(label(page)).toHaveText("Copilot");
  // Its own colour, not the one of plan mode.
  const frame = await token(page, "var(--copilot)", "color");
  await field(page).focus();
  await expect(shell(page)).toHaveCSS("border-top-color", frame);
  for (const [name, value] of THEMES) {
    await theme(page, value);
    expect(await token(page, "var(--copilot)")).not.toBe(await token(page, "var(--plan)"));
    await page.screenshot({ path: `${SHOTS}/copilot-desktop-${name}.png` });
    await field(page).fill("");
    await page.screenshot({ path: `${SHOTS}/copilot-desktop-${name}-empty.png` });
    await add(page).click();
    await page.screenshot({ path: `${SHOTS}/copilot-desktop-${name}-menu.png` });
    await page.keyboard.press("Escape");
    await field(page).fill("something written");
  }

  await label(page).click();
  await mode(page, false);
  await expect(field(page)).toBeFocused();
  await expect(field(page)).toHaveValue("something written");
  await page.reload();
  await mode(page, false);
});

test("from the keyboard: the menu turns it on, the label turns it off", async ({ veloce, browsers }) => {
  await start(veloce);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");

  await add(page).focus();
  await page.keyboard.press("Enter");
  await item(page, "Copilot mode").focus();
  await page.keyboard.press("Space");
  await mode(page, true);

  // The label is just before the field in the order of the keys.
  await field(page).focus();
  await page.keyboard.press("Shift+Tab");
  await expect(label(page)).toBeFocused();
  await expect(label(page)).toHaveCSS("outline-style", "solid");
  await page.keyboard.press("Enter");
  await mode(page, false);
  await expect(field(page)).toBeFocused();
});

test("on a phone: the label, the words and the menu fit, during a call too", async ({ veloce, browsers }) => {
  mkdirSync(SHOTS, { recursive: true });
  const voice = await fakeVoice();
  await start(veloce, MOCK + voice.config);
  const page = await browsers.paired(PHONE);
  await newConversation(page, "atlas");
  const fits = async () => {
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    expect(await shell(page).evaluate((e) => e.scrollWidth > e.clientWidth + 1)).toBe(false);
  };

  await choose(page, "Copilot mode");
  await mode(page, true);
  await fits();
  expect(await tappable(label(page))).toBe(true);
  // The whole hint shows: the field has grown to hold it.
  expect(await field(page).evaluate((e) => e.scrollHeight <= e.clientHeight + 1)).toBe(true);
  for (const [name, value] of THEMES) {
    await theme(page, value);
    await page.screenshot({ path: `${SHOTS}/copilot-phone-${name}.png` });
    await add(page).click();
    await page.screenshot({ path: `${SHOTS}/copilot-phone-${name}-menu.png` });
    await page.keyboard.press("Escape");
  }

  await page.getByRole("button", { name: "Talk", exact: true }).click();
  const call = page.getByRole("region", { name: "Voice call" });
  await expect(call).toHaveAttribute("data-voice", "listening");
  await expect(field(page)).toBeHidden();
  await expect(label(page)).toBeVisible();
  await fits();
  // While listening, the frame is the one of the mode.
  await expect(shell(page)).toHaveCSS("border-top-color", await token(page, "var(--copilot)"));
  for (const [name, value] of THEMES) {
    await theme(page, value);
    await page.screenshot({ path: `${SHOTS}/copilot-phone-${name}-call.png` });
  }
  await label(page).click();
  await expect(label(page)).toHaveCount(0);
  await expect(page.locator("form.prompt-shell.is-copilot")).toHaveCount(0);
  await expect(call).toBeVisible();
  voice.close();
});

// These need the server to keep the modes and the goal apart (the engine).
test.describe("with the engine", () => {
  test("copilot mode and plan mode turn each other off", async ({ veloce, browsers }) => {
    await start(veloce);
    const page = await browsers.paired(DESKTOP);
    await newConversation(page, "atlas");
    const plan = page.locator("form.prompt-shell.is-plan");

    await choose(page, "Plan mode");
    await expect(plan).toHaveCount(1);
    await choose(page, "Copilot mode");
    await mode(page, true);
    await expect(plan).toHaveCount(0);
    await choose(page, "Plan mode");
    await expect(plan).toHaveCount(1);
    await mode(page, false);
  });

  test("turning copilot mode on pauses the goal, and the bar says why", async ({ veloce, browsers }) => {
    await start(veloce);
    const page = await browsers.paired(DESKTOP);
    await newConversation(page, "atlas");
    await field(page).fill(`/goal ${SLOW}`);
    await field(page).press("Enter");
    const window = page.getByRole("dialog", { name: "Start the goal" });
    await window.getByRole("button", { name: "Start", exact: true }).click();
    const goal = page.getByRole("region", { name: "Goal", exact: true });
    await expect(goal).toContainText("Turn 1/20");

    await choose(page, "Copilot mode");
    await mode(page, true);
    await expect(goal).toContainText("Paused · copilot mode");
    await goal.getByRole("button", { expanded: false }).click();
    await expect(goal).toContainText("Copilot mode is on.");
    await page.goto("/");
    await expect(page.getByRole("listitem").filter({ hasText: "atlas" })).toContainText("copilot mode");
  });

  test("a goal cannot start in copilot mode", async ({ veloce, browsers }) => {
    await start(veloce);
    const page = await browsers.paired(DESKTOP);
    await newConversation(page, "atlas");
    await choose(page, "Copilot mode");
    await mode(page, true);
    await field(page).fill(`/goal ${SLOW}`);
    await field(page).press("Enter");
    const window = page.getByRole("dialog", { name: "Start the goal" });
    await window.getByRole("button", { name: "Start", exact: true }).click();
    // The server says why, and nothing starts.
    await expect(page.getByText("a goal cannot run in copilot mode", { exact: false })).toBeVisible();
    await expect(window).toBeVisible();
    await expect(page.getByRole("region", { name: "Goal", exact: true })).toHaveCount(0);
  });
});
