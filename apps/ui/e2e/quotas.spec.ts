// The subscription limits: a fake `claude` tells its windows in its stream, as
// the real one does, and the gauge follows at the end of each turn.
import { chmodSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { newConversation, putVibe, say } from "./helpers";
import { bot, DESKTOP, expect, MOCK, PHONE, test, type Veloce } from "./veloce";

type QuotaReading = {
  provider: string;
  kind: string;
  windows: { kind: string; used_percent: number; resets_at?: number }[];
};

const VIBE_BOT = 'name = "vibe"\nprovider = "mistral-vibe"\nmodel = "mistral-5-0-nano"\ntools = []\n';

const runCount = (path: string) =>
  existsSync(path) ? readFileSync(path, "utf8").trim().split("\n").filter(Boolean).length : 0;

const event = (five: number, week: number) => {
  const resetsAt = Math.floor(Date.now() / 1000) + 3600;
  return [
    {
      type: "rate_limit_event",
      rate_limit_info: {
        status: "allowed",
        unifiedWindows: {
          five_hour: { utilization: five, resetsAt },
          seven_day: { utilization: week, resetsAt: resetsAt + 86_400 },
        },
      },
    },
    {
      type: "stream_event",
      event: { type: "content_block_delta", delta: { type: "text_delta", text: `answer at ${five}` } },
    },
    { type: "stream_event", event: { type: "content_block_stop" } },
    {
      type: "result", subtype: "success", is_error: false, stop_reason: "end_turn",
      usage: { input_tokens: 1, output_tokens: 1 },
    },
  ].map((e) => `${JSON.stringify(e)}\n`).join("");
};

async function install(veloce: Veloce) {
  const out = join(veloce.root, "claude-out");
  const program = join(veloce.root, "claude");
  // Asked for its models first (`initialize`), its input staying open.
  const models = JSON.stringify({
    type: "control_response",
    response: { response: { models: [{ value: "haiku" }] } },
  });
  writeFileSync(
    program,
    `#!/bin/sh
read -r first
case "$first" in *control_request*) echo '${models}'; exit 0 ;; esac
cat > /dev/null
cat "${out}"
`,
  );
  chmodSync(program, 0o755);
  writeFileSync(out, event(0.425, 0.1));
  await veloce.install(
    { atlas: 'name = "atlas"\nprovider = "cc"\nmodel = "haiku"\ntools = []\n' },
    `[providers.cc]\nkind = "claude-code"\ncommand = "${program}"\n`,
  );
  return (five: number, week: number) => writeFileSync(out, event(five, week));
}

for (const [name, size] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`${name}: the gauge follows the end of each turn`, async ({ veloce, browsers }) => {
    const next = await install(veloce);
    const page = await browsers.paired(size);
    await newConversation(page, "atlas");
    const gauge = page.getByRole("button", { name: /^Subscription limits/ });

    // Nothing read yet: said so, and never 0 %.
    await expect(gauge).toHaveCount(1);
    await expect(gauge).toHaveAccessibleName(/unavailable/);
    await expect(gauge).toHaveAttribute("data-tone", "unavailable");

    await say(page, "atlas", "one");
    await expect(page.getByText("answer at 0.425")).toBeVisible();
    await expect(gauge).toHaveAccessibleName(/43 % used/);
    await expect(gauge).toHaveAttribute("data-tone", "ok");

    next(0.2, 0.95);
    await say(page, "atlas", "two");
    await expect(gauge).toHaveAccessibleName(/95 % used/);
    await expect(gauge).toHaveAttribute("data-tone", "danger");

    await gauge.click();
    const dialog = page.getByRole("dialog", { name: "Subscription limits" });
    await expect(dialog.getByRole("img", { name: "5 hours : 20 %" })).toBeVisible();
    await expect(dialog.getByRole("img", { name: "Week : 95 %" })).toBeVisible();
    await expect(dialog).toContainText("resets");
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);

    // On every page, without going through Settings.
    for (const path of ["/", "/bots", "/settings"]) {
      await page.goto(path);
      await expect(gauge).toHaveCount(1);
      await expect(gauge).toBeVisible();
      await expect(gauge).toHaveAccessibleName(/95 % used/);
    }
  });
}

test("no gauge when no bot uses a subscription", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") }, MOCK);
  const page = await browsers.paired(DESKTOP);
  expect(await veloce.rpc("quotas.get", {})).toEqual([]);
  await page.goto("/");
  await expect(page.getByRole("heading").first()).toBeVisible();
  await expect(page.getByRole("button", { name: /^Subscription limits/ })).toHaveCount(0);
});

test("in a conversation, the gauge is that of the provider that answers there", async ({ veloce, browsers }) => {
  const program = (name: string, five: number, model = "haiku") => {
    const out = join(veloce.root, `${name}-out`);
    const path = join(veloce.root, name);
    const models = JSON.stringify({
      type: "control_response",
      response: { response: { models: [{ value: model }] } },
    });
    writeFileSync(out, event(five, 0.01));
    writeFileSync(
      path,
      `#!/bin/sh
read -r first
case "$first" in *control_request*) echo '${models}'; exit 0 ;; esac
cat > /dev/null
cat "${out}"
`,
    );
    chmodSync(path, 0o755);
    return `[providers.${name}]\nkind = "claude-code"\ncommand = "${path}"\n`;
  };
  const on = (name: string, provider: string) =>
    `name = "${name}"\nprovider = "${provider}"\nmodel = "haiku"\ntools = []\n`;
  await veloce.install(
    { low: on("low", "one"), high: on("high", "two"), plain: bot("plain") },
    `${MOCK}\n${program("one", 0.12)}${program("two", 0.42)}${program("three", 0.66, "sonnet")}`,
  );
  const page = await browsers.paired(DESKTOP);
  const gauge = page.getByRole("button", { name: /^Subscription limits/ });

  await newConversation(page, "high");
  await say(page, "high", "hello");
  await expect(gauge).toHaveAccessibleName(/42 % used/);
  await newConversation(page, "low");
  await expect(gauge).toHaveAccessibleName(/unavailable/);
  await say(page, "low", "hello");
  await expect(gauge).toHaveAccessibleName(/12 % used/);
  const low = new URL(page.url()).pathname;

  // Elsewhere, the most used one; and back, also after a reload.
  await page.goto("/bots");
  await expect(gauge).toHaveAccessibleName(/42 % used/);
  await page.goto(low);
  await expect(gauge).toHaveAccessibleName(/12 % used/);

  // Another model in the same conversation: a provider that no bot runs on.
  await page.getByRole("button", { name: /^Model:/ }).click();
  await page.getByRole("option", { name: "sonnet", exact: true }).click();
  await expect(gauge).toHaveAccessibleName(/unavailable/);
  await say(page, "low", "again");
  await expect(gauge).toHaveAccessibleName(/66 % used/);

  // A provider without a plan: no percentage of another one.
  await newConversation(page, "plain");
  await expect(page.getByRole("textbox", { name: "Message plain" })).toBeVisible();
  await expect(gauge).toHaveCount(0);
});

for (const [name, size] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`${name}: Mistral Vibe shows its monthly subscription allowance`, async ({
    veloce,
    browsers,
  }) => {
    const runs = putVibe(veloce, "Vibe plan: 12% used, resets on 3 Feb 2099.");
    await veloce.install({ vibe: VIBE_BOT });

    // The first answer is the last snapshot; the reading continues outside the RPC.
    const initial = await veloce.rpc<QuotaReading[]>("quotas.get");
    expect(initial).toHaveLength(1);
    expect(initial[0]).toMatchObject({
      provider: "mistral-vibe",
      kind: "mistral_vibe",
    });

    const page = await browsers.paired(size);
    await newConversation(page, "vibe");
    const gauge = page.getByRole("button", { name: /^Subscription limits/ });
    await expect(gauge).toHaveAccessibleName(/Mistral Vibe, 12 % used/, { timeout: 20_000 });
    await expect(gauge).toHaveAttribute("data-tone", "ok");

    await expect
      .poll(async () => {
        const list = await veloce.rpc<QuotaReading[]>("quotas.get");
        return list.find((q) => q.provider === "mistral-vibe")?.windows;
      })
      .toEqual([
        { kind: "monthly", used_percent: 12, resets_at: Date.UTC(2099, 1, 3) / 1000 },
      ]);

    await gauge.click();
    const dialog = page.getByRole("dialog", { name: "Subscription limits" });
    await expect(dialog).toContainText("Mistral Vibe");
    await expect(dialog.getByRole("img", { name: "Month : 12 %" })).toBeVisible();
    await expect(dialog).toContainText("resets");
    await page.keyboard.press("Escape");

    // The status page and the quota HUD share one throttled reader.
    for (let i = 0; i < 3; i++) await veloce.rpc("quotas.get");
    expect(runCount(runs)).toBe(1);
  });
}

test("an unreadable Mistral Vibe allowance stays unavailable, never zero", async ({
  veloce,
  browsers,
}) => {
  const runs = putVibe(veloce, "Unable to read the Vibe plan usage.");
  await veloce.install({ vibe: VIBE_BOT });
  const initial = await veloce.rpc<QuotaReading[]>("quotas.get");
  expect(initial[0].windows).toEqual([]);
  await expect.poll(() => runCount(runs)).toBe(1);

  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "vibe");
  const gauge = page.getByRole("button", { name: /^Subscription limits/ });
  await expect(gauge).toHaveAccessibleName(/Mistral Vibe, unavailable/, { timeout: 20_000 });
  await expect(gauge).toHaveAttribute("data-tone", "unavailable");

  for (let i = 0; i < 3; i++) {
    const list = await veloce.rpc<QuotaReading[]>("quotas.get");
    expect(list.find((q) => q.provider === "mistral-vibe")?.windows).toEqual([]);
  }
  expect(runCount(runs)).toBe(1);
});
