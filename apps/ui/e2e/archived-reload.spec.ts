// An exchange with another bot looks the same before and after F5: the server
// keeps what the consulted bot did (`traces`), the page replays it through the
// path of the live events. Numbers are those of chat-mockup.spec.ts.
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { DatabaseSync } from "node:sqlite";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { look, newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, MOCK, PHONE, test } from "./veloce";

const FOLDED = ".cartouche.collab";
const BAR = `[role="region"][aria-label="Calls to other bots under way"]`;
const ASK_LINE = ".cartouche:not(.collab)";

/**
 * `lead` asks `x`; `x` thinks, writes a file (a diff) and answers. While `gate`
 * is closed, `x` does not start.
 */
async function service() {
  let release: () => void = () => {};
  let gate: Promise<void> | undefined;
  const server = createServer((request, response) => {
    if (request.url === "/v1/models") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ data: ["lead", "x"].map((id) => ({ id })) }));
      return;
    }
    let body = "";
    request.on("data", (d) => (body += d));
    request.on("end", async () => {
      const { model, messages } = JSON.parse(body);
      const after = messages.at(-1).role === "tool";
      if (model === "x" && !after) await gate;
      const chunks: object[] = [];
      let finish = "stop";
      if (after) {
        const text = model === "lead" ? "lead is finished." : "x changed the greeting.";
        chunks.push({ content: text });
      } else if (model === "lead") {
        const args = { bot: "x", question: "Change the greeting to hello" };
        chunks.push({ tool_calls: [call("ask", args)] });
        finish = "tool_calls";
      } else {
        chunks.push({ reasoning_content: "Checking the greeting file." });
        chunks.push({ tool_calls: [call("write", { path: "greeting.txt", content: "hello\nworld\n" })] });
        finish = "tool_calls";
      }
      response.writeHead(200, { "Content-Type": "text/event-stream" });
      for (const delta of chunks) response.write(`data: ${JSON.stringify({ choices: [{ delta }] })}\n\n`);
      const end = { choices: [{ delta: {}, finish_reason: finish }] };
      response.end(`data: ${JSON.stringify(end)}\n\ndata: [DONE]\n\n`);
    });
  });
  const call = (name: string, args: object) => ({
    index: 0,
    id: `${name}-1`,
    type: "function",
    function: { name, arguments: JSON.stringify(args) },
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`,
    close: () => server.close(),
    hold: () => (gate = new Promise<void>((done) => (release = done))),
    release: () => release(),
  };
}

const spec = (name: string, tools: string) =>
  `name = "${name}"\nprovider = "s"\nmodel = "${name}"\ntools = ${tools}\npolicy = "yolo"\n`;
const BOTS = { // A called bot has no tool its caller lacks.
  lead: spec("lead", `["ask", "write"]`), x: spec("x", `["write"]`), atlas: bot("atlas") };
const withService = (url: string) => `${MOCK}\n[providers.s]\nkind = "openai"\nbase_url = "${url}"\n`;

/** What the folded line shows, to compare before and after F5. */
async function folded(page: Page) {
  const cart = page.locator(FOLDED);
  await expect(cart).toHaveCount(1);
  const row = cart.locator(":scope > button.row");
  return {
    height: (await cart.boundingBox())!.height,
    name: await row.locator("strong").innerText(),
    last: await row.locator(".sum").innerText(),
    avatar: await row.locator(".lcd .companion").count(),
    state: (
      await row
        .locator(":scope > span:not(.lcd):not(.text):not(.chev):not(.busy):not(.ticket):not(.status)")
        .allInnerTexts()
    )
      .join(" ")
      .trim(),
  };
}
/** Seconds written in "12 s" (or "1 min 5 s"). */
const seconds = (state: string) => {
  const [, min = "0", sec = "0"] = /^(?:(\d+) min )?(\d+) s$/.exec(state) ?? [];
  return Number(min) * 60 + Number(sec);
};

async function exchange(veloce: Parameters<Parameters<typeof test>[2]>[0]["veloce"], model: Awaited<ReturnType<typeof service>>) {
  await veloce.install(BOTS, withService(model.url));
}

test.use({ actionTimeout: 8000 });

/** How long a call has lasted before the reload, in the test of a reload during a call. */
const WAIT = 3000;

for (const [device, options] of [["desktop", DESKTOP], ["phone", PHONE]] as const) {
  test(`${device}: a finished exchange is the same after a real reload`, async ({ veloce, browsers }) => {
    const model = await service();
    try {
      await exchange(veloce, model);
      const page = await browsers.paired(options);
      await newConversation(page, "lead");
      await say(page, "lead", "go");
      await expect(page.getByText("lead is finished.")).toBeVisible({ timeout: 30_000 });
      await expect(page.locator(BAR)).toBeHidden({ timeout: 10_000 });

      // A flat line: 28px with a mouse, 40px under a finger.
      const least = device === "phone" ? 40 : 28;
      const before = await folded(page);
      expect(before.height).toBeGreaterThanOrEqual(least);
      expect(before.height).toBeLessThanOrEqual(48);
      expect(before.name).toBe("x was consulted");
      expect(before.state).toMatch(/^\d+ s$/);
      expect(before.avatar).toBe(1);
      // The call is shown by the exchange alone, live: no "Ask x" line.
      await expect(page.locator(ASK_LINE).filter({ hasText: "Ask x" })).toHaveCount(0);

      await page.reload();
      await expect(page.getByText("lead is finished.")).toBeVisible();
      const after = await folded(page);
      expect(after.height).toBeGreaterThanOrEqual(least);
      expect(after.height).toBeLessThanOrEqual(48);
      expect({ ...after, state: "" }).toEqual({ ...before, state: "" });
      expect(after.state).toMatch(/^\d+ s$/);
      // Measured here, then given by the server: within a second or two.
      expect(Math.abs(seconds(after.state) - seconds(before.state))).toBeLessThanOrEqual(2);
      await expect(page.locator(ASK_LINE).filter({ hasText: /Ask x/ })).toHaveCount(0);
      await expect(page.getByText("Ask x")).toHaveCount(0);

      // Opened: the whole timeline.
      const box = page.locator(FOLDED);
      await box.locator(":scope > button.row").click();
      await expect(box).toContainText("Request from lead");
      await expect(box).toContainText("Change the greeting to hello");
      const thinking = box.locator(".cartouche.other", { hasText: "Thinking" }).first();
      await expect(thinking).toBeVisible();
      // Neither a duration nor a level on the reflection.
      await expect(thinking.locator(":scope > button.row strong")).toHaveText("Thinking");
      await expect(thinking.locator(":scope > button.row .sum")).toHaveText("Checking the greeting file.");
      const tool = box.locator(".cartouche.files", { hasText: "greeting.txt" }).first();
      await tool.locator(":scope > button.row").click();
      await expect(tool.locator(".details .scroll-x").first()).toContainText("hello");
      await expect(tool.locator(".details .scroll-x").first()).toContainText("world");
      await expect(box).toContainText("Reply from x");
      await expect(box).toContainText("x changed the greeting.");
      const scroller = await page.locator(".scroll").evaluate((e) => [e.scrollWidth, e.clientWidth]);
      expect(scroller[0]).toBeLessThanOrEqual(scroller[1]);
    } finally {
      model.close();
    }
  });
}

test("a conversation kept before traces existed still shows its exchange", async ({ veloce, browsers }) => {
  const model = await service();
  try {
    await exchange(veloce, model);
    const page = await browsers.paired(DESKTOP);
    await newConversation(page, "lead");
    await say(page, "lead", "go");
    await expect(page.getByText("lead is finished.")).toBeVisible({ timeout: 30_000 });
    await expect(page.locator(FOLDED)).toHaveCount(1);

    // Back to what an older server left: the table is there, empty.
    await veloce.stop();
    const db = new DatabaseSync(join(veloce.data, "veloce.db"));
    expect(db.prepare("DELETE FROM traces").run().changes).toBe(1);
    db.close();
    await veloce.start();

    await page.reload();
    await expect(page.getByText("lead is finished.")).toBeVisible();
    const line = await folded(page);
    expect(line.name).toBe("x was consulted");
    expect(line.state).toBe("");
    expect(line.avatar).toBe(1);
    expect(line.height).toBeGreaterThanOrEqual(28);
    expect(line.height).toBeLessThanOrEqual(48);
    await expect(page.getByText("Ask x")).toHaveCount(0);
    await page.locator(FOLDED).locator(":scope > button.row").click();
    await expect(page.locator(FOLDED)).toContainText("Request from lead");
    await expect(page.locator(FOLDED)).toContainText("Change the greeting to hello");
    await expect(page.locator(FOLDED)).toContainText("Reply from x");
    await expect(page.locator(FOLDED)).toContainText("x changed the greeting.");
  } finally {
    model.close();
  }
});

test("F5 during a call: the bar comes back, then the exchange is archived", async ({ veloce, browsers }) => {
  const model = await service();
  try {
    model.hold();
    await exchange(veloce, model);
    const page = await browsers.paired(DESKTOP);
    await newConversation(page, "lead");
    await say(page, "lead", "go");
    await expect(page.locator(BAR)).toBeVisible();
    await expect(page.locator(BAR)).toContainText("x");
    // The call is under way, held by the model: it has lasted at least what
    // the clock shows from here. The page only waits for that clock.
    const since = Date.now();
    await expect.poll(() => Date.now() - since, { timeout: 15_000 }).toBeGreaterThanOrEqual(WAIT);

    await page.reload();
    await expect(page.locator(BAR)).toBeVisible();
    await expect(page.locator(BAR)).toContainText("x");
    // Under way: one line, in progress, no duration yet.
    const running = page.locator(FOLDED).locator(":scope > button.row");
    await expect(running).toHaveCount(1);
    await expect(running).toContainText("In progress");
    model.release();

    await expect(page.getByText("lead is finished.")).toBeVisible({ timeout: 30_000 });
    await expect(page.locator(BAR)).toBeHidden({ timeout: 10_000 });
    const line = await folded(page);
    expect(line.state).toMatch(/^\d+ s$/);
    // The start is the server's, not the time of the reload.
    expect(seconds(line.state)).toBeGreaterThanOrEqual(WAIT / 1000);
    expect(line.height).toBeLessThanOrEqual(48);
    await expect(page.getByText("Ask x")).toHaveCount(0);

    // And once more after the end.
    await page.reload();
    await expect(page.getByText("lead is finished.")).toBeVisible();
    expect((await folded(page)).name).toBe("x was consulted");
  } finally {
    model.close();
  }
});

test("F5 while a consulted bot waits for the user: the request comes back, then the exchange is archived", async ({
  veloce,
  browsers,
}) => {
  const model = await service();
  try {
    await veloce.install(
      // The caller's rights cap the consulted bot's: both are strict.
      Object.fromEntries(
        Object.entries(BOTS).map(([k, v]) => [k, v.replace('policy = "yolo"', 'policy = "strict"')]),
      ),
      withService(model.url),
    );
    const page = await browsers.paired(DESKTOP);
    await newConversation(page, "lead");
    await say(page, "lead", "go");
    await look(page);
    await page.reload();
    const request = await look(page);
    await expect(request).toContainText("greeting.txt");
    await expect(page.locator(BAR)).toBeVisible();
    await request.getByRole("button", { name: "Allow" }).click();
    await expect(page.getByText("lead is finished.")).toBeVisible({ timeout: 30_000 });
    await expect(page.locator(BAR)).toBeHidden({ timeout: 10_000 });
    expect((await folded(page)).state).toMatch(/^\d+ s$/);
    await expect(page.getByText("Ask x")).toHaveCount(0);
  } finally {
    model.close();
  }
});
