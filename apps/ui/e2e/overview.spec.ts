// The overview page: bots at work and the one they consult, a permission answered
// from the page, a question, and a conversation that turns unread then read.
// Screenshots of the page go to /var/tmp/overview-shots/.
import { mkdirSync } from "node:fs";
import { createServer, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";
import { newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const SHOTS = "/var/tmp/overview-shots";
mkdirSync(SHOTS, { recursive: true });

type Message = { role: string };

function send(response: ServerResponse, text: string, calls: [string, object][] = []) {
  const delta = calls.length
    ? {
        tool_calls: calls.map(([name, args], index) => ({
          index,
          id: `${name}-${index}`,
          type: "function",
          function: { name, arguments: JSON.stringify(args) },
        })),
      }
    : { content: text };
  response.writeHead(200, { "Content-Type": "text/event-stream" });
  response.write(`data: ${JSON.stringify({ choices: [{ delta }] })}\n\n`);
  const end = { choices: [{ delta: {}, finish_reason: calls.length ? "tool_calls" : "stop" }] };
  response.end(`data: ${JSON.stringify(end)}\n\ndata: [DONE]\n\n`);
}

/** `lead` consults `left` and `right` in the background; those two wait until released. */
async function service() {
  const held = new Map<string, () => void>();
  const server = createServer((request, response) => {
    if (request.url === "/v1/models") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ data: ["lead", "left", "right"].map((id) => ({ id })) }));
      return;
    }
    let body = "";
    request.on("data", (d) => (body += d));
    request.on("end", () => {
      const { model, messages } = JSON.parse(body) as { model: string; messages: Message[] };
      const step = messages.filter((m) => m.role === "assistant").length;
      if (model === "lead") {
        if (step) return send(response, "Asked them.");
        const asks: [string, object][] = ["left", "right"].map((b) => [
          "ask",
          { bot: b, question: `look ${b}`, wait: false },
        ]);
        return send(response, "", asks);
      }
      held.set(model, () => {
        held.delete(model);
        if (model === "left" && !step) {
          send(response, "", [["write", { path: "left.txt", content: "left" }]]);
        } else send(response, `${model} found it.`);
      });
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`,
    release: async (model: string) => {
      await expect.poll(() => held.has(model)).toBe(true);
      held.get(model)!();
    },
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

const spec = (name: string, tools: string) =>
  `name = "${name}"\nprovider = "s"\nmodel = "${name}"\ntools = ${tools}\npolicy = "strict"\n`;

/** The request opens its window over any page; the page has the same keys under it. */
async function putAside(page: Page) {
  const window = page.getByRole("dialog", { name: "Your permission is needed" });
  await expect(window).toBeVisible();
  await window.getByRole("button", { name: "Close" }).click();
  await expect(window).toBeHidden();
}

/** The page in both sizes and both themes; no horizontal overflow anywhere. */
async function shoot(page: Page, name: string) {
  const sizes = [
    ["phone", { width: 390, height: 600 }],
    ["desktop", DESKTOP.viewport!],
  ] as const;
  for (const theme of ["nocturne", "daylight"] as const) {
    await page.evaluate((value) => localStorage.setItem("veloce.theme", value), theme);
    await page.reload();
    for (const [size, viewport] of sizes) {
      await page.setViewportSize(viewport);
      await expect(page.getByRole("heading", { name: "Overview", level: 1 })).toBeVisible();
      await page.screenshot({ path: `${SHOTS}/${name}-${size}-${theme}.png` });
      const scroll = page.locator(".scroll");
      expect(await scroll.evaluate((e) => e.scrollWidth - e.clientWidth), `${size} ${theme}`).toBe(0);
      // No tab label cut short, in this language.
      const cut = await page.locator("nav ul a").evaluateAll((links) =>
        links.filter((a) => a.scrollWidth > a.clientWidth).map((a) => a.textContent),
      );
      expect(cut, `tabs cut on ${size}`).toEqual([]);
    }
  }
  await page.setViewportSize(DESKTOP.viewport!);
}

test("a bot and the two it consults, a permission answered from the page", async ({
  veloce,
  browsers,
}) => {
  const model = await service();
  await veloce.install(
    {
      lead: spec("lead", `["ask", "write"]`),
      left: spec("left", `["write"]`),
      right: spec("right", `[]`),
    },
    `[providers.s]\nkind = "openai"\nbase_url = "${model.url}"\n`,
  );
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "lead");
  await say(page, "lead", "go");
  await expect(page.getByText("Asked them.")).toBeVisible();

  // The tab is the first of the sidebar.
  await expect(page.locator("nav ul a").first()).toHaveAccessibleName("Overview");
  await page.locator("nav ul a").first().click();
  await expect(page).toHaveURL(/\/overview$/);

  const card = page.locator('[data-conversation]');
  await expect(card).toHaveCount(1);
  await expect(card).toContainText("lead");
  const calls = card.locator(".call");
  await expect(calls).toHaveCount(2);
  await expect(calls.filter({ hasText: "left" })).toContainText("background");
  await expect(calls.filter({ hasText: "right" })).toContainText("background");
  await expect(card).toContainText("for ");
  await shoot(page, "calls");

  // `left` writes a file: the request is on the page.
  await model.release("left");
  await putAside(page);
  const waiting = page.locator('li.ask[data-kind="permission"]');
  await expect(waiting).toContainText("left.txt");
  await expect(card).toContainText("Needs your OK");
  await shoot(page, "permission");
  // The reloads of the shots opened the window again.
  await putAside(page);
  await waiting.getByRole("button", { name: "Allow" }).click();
  await expect(waiting).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);

  await model.release("left");
  await model.release("right");
  await expect(calls).toHaveCount(0);
  // Done and not read yet: it waits for the human. Opened, it is read.
  const unread = page.locator('li.ask[data-kind="unread"]');
  await expect(unread).toHaveCount(1);
  await unread.getByRole("link").click();
  await expect(page).toHaveURL(/\/c\/\d+$/);
  await page.locator("nav ul a").first().click();
  await expect(unread).toHaveCount(0);
  // Both tickets are over, and stay listed with their answers.
  await expect(card).toHaveCount(0);
  await expect(page.locator('li.task[data-state="done"]')).toHaveCount(2);
  // At rest, folded at the bottom.
  const rest = page.locator("details.rest");
  await expect(rest).toContainText("At rest (1)");
  await rest.locator("summary").click();
  await expect(rest.getByRole("link", { name: /lead/ })).toBeVisible();
  model.close();
});

test("a refused permission is refused from the page too", async ({ veloce, browsers }) => {
  await veloce.install({ careful: bot("careful", "strict") });
  const page = await browsers.paired(PHONE);
  await newConversation(page, "careful");
  await say(page, "careful", `!call write ${JSON.stringify({ path: "no.txt", content: "no" })}`);
  await expect(page.getByRole("dialog", { name: "Your permission is needed" })).toBeVisible();
  await page.goto("/overview");
  await putAside(page);
  const waiting = page.locator('li.ask[data-kind="permission"]');
  await expect(waiting).toContainText("no.txt");
  await waiting.getByRole("button", { name: "Deny" }).click();
  await expect(waiting).toHaveCount(0);
  await expect(page.locator('[data-conversation]')).toHaveCount(0);
});

test("a question waits under « Waiting for you » and opens its conversation", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ asker: bot("asker", "yolo") });
  const page = await browsers.paired(PHONE);
  await newConversation(page, "asker");
  const question = { title: "Which format?", header: "Format", kind: "confirm" };
  await say(page, "asker", `!call ask_user ${JSON.stringify({ questions: [question] })}`);
  await expect(page.locator('[data-series="pending"]')).toBeVisible();

  await page.goto("/overview");
  const row = page.locator('li.ask[data-kind="questions"]');
  await expect(row).toContainText("asker");
  await expect(row).toContainText("1 question");
  await shoot(page, "question");
  // The same in French: the longest label of the dock is « Vue d'ensemble ».
  await page.evaluate(() => localStorage.setItem("veloce.locale", "fr"));
  await page.reload();
  await expect(page.getByRole("heading", { name: "Vue d'ensemble", level: 1 })).toBeVisible();
  await expect(row).toContainText("1 question");
  const labels = page.locator("nav ul a .label");
  await expect(labels.first()).toHaveText("Vue d'ensemble");
  expect(
    await labels.evaluateAll((all) => all.filter((l) => l.scrollWidth > l.clientWidth).length),
  ).toBe(0);
  await page.screenshot({ path: `${SHOTS}/question-phone-fr.png` });
  await page.evaluate(() => localStorage.setItem("veloce.locale", "en"));
  await page.reload();
  await row.getByRole("link").click();
  await expect(page).toHaveURL(/\/c\/\d+$/);
  await expect(page.locator('[data-series="pending"]')).toBeVisible();
});

test("an unread conversation has its dot, and loses it when it is opened", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ quick: bot("quick", "strict") });
  const created = await veloce.rpc<{ id: number }>("conversation.create", { bot: "quick" });
  await veloce.rpc("message.send", { conversation: created.id, text: "hello" });

  const page = await browsers.paired(PHONE);
  await page.goto("/");
  const dot = page.getByRole("img", { name: "Unread" });
  await expect(dot).toHaveCount(1);

  await page.goto("/overview");
  const row = page.locator('li.ask[data-kind="unread"]');
  await expect(row).toHaveCount(1);
  await shoot(page, "unread");

  // Opened: read, here and for every device.
  await row.getByRole("link").click();
  await expect(page).toHaveURL(new RegExp(`/c/${created.id}$`));
  await expect(page.getByText("hello").first()).toBeVisible();
  await expect
    .poll(async () => (await veloce.rpc<{ unread?: boolean }[]>("conversation.list"))[0].unread)
    .toBeUndefined();
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Chats" })).toBeVisible();
  await expect(dot).toHaveCount(0);

  // A second device looking at the list hears it too.
  const other = await browsers.paired(DESKTOP);
  await other.goto("/");
  await expect(other.getByRole("heading", { name: "Chats" })).toBeVisible();
  await veloce.rpc("message.send", { conversation: created.id, text: "again" });
  // The first page shows the chat? It is on the list: unread comes back.
  await expect(page.getByRole("img", { name: "Unread" })).toHaveCount(1);
  await expect(other.getByRole("img", { name: "Unread" })).toHaveCount(1);
  await page.getByRole("link", { name: /hello/ }).first().click();
  await expect(other.getByRole("img", { name: "Unread" })).toHaveCount(0);
});

test("the conversation being watched does not turn unread when its turn ends", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ quick: bot("quick", "strict") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "quick");
  await say(page, "quick", "hello there");
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
  await expect(page.getByText("hello there").first()).toBeVisible();
  await expect
    .poll(async () => (await veloce.rpc<{ unread?: boolean }[]>("conversation.list"))[0].unread)
    .toBeUndefined();
});
