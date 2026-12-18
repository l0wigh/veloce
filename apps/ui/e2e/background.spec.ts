// Two bots consulted in the background while the user goes on writing. A small
// model service holds their replies until the test lets them go.
import { createServer, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import type { Page, TestInfo } from "@playwright/test";
import { newConversation, say } from "./helpers";
import { DESKTOP, expect, PHONE, test } from "./veloce";

type Message = { role: string; content: unknown };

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
  const finish_reason = calls.length ? "tool_calls" : "stop";
  response.writeHead(200, { "Content-Type": "text/event-stream" });
  response.write(`data: ${JSON.stringify({ choices: [{ delta }] })}\n\n`);
  const end = { choices: [{ delta: {}, finish_reason }] };
  response.end(`data: ${JSON.stringify(end)}\n\ndata: [DONE]\n\n`);
}

async function service() {
  const held = new Map<string, () => void>();
  let replies = 0;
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
        if (step) return send(response, `Reply ${++replies}.`);
        const asks: [string, object][] = ["left", "right"].map((bot) => [
          "ask",
          { bot, question: `look ${bot}`, wait: false },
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

async function capture(page: Page, info: TestInfo, name: string) {
  for (const [size, context] of [
    ["wide", DESKTOP],
    ["narrow", PHONE],
  ] as const) {
    await page.setViewportSize(context.viewport!);
    await info.attach(`${name}-${size}`, {
      body: await page.screenshot({ path: join(info.outputDir, `${name}-${size}.png`) }),
      contentType: "image/png",
    });
    const scroll = page.locator(".scroll");
    expect(await scroll.evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
  }
  await page.setViewportSize(DESKTOP.viewport!);
}

test("two bots in the background, a message meanwhile, then their answers", async ({
  veloce,
  browsers,
}, info) => {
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

  // One line per call, the exchange's; the "Ask …" line of the tool is not drawn.
  const calls = page.locator(".cartouche.collab > button.row");
  const toolLines = page.locator(".cartouche:not(.collab)");
  await expect(page.getByText("Reply 1.")).toBeVisible();
  await expect(calls).toHaveCount(2);
  await expect(toolLines).toHaveCount(0);
  await expect(calls.filter({ hasText: "In background" })).toHaveCount(2);
  await expect(calls.first()).toContainText("#1");
  await expect(calls.last()).toContainText("#2");
  await expect(page.getByText("Answer expected from left, right")).toBeVisible();
  await expect(page.getByRole("button", { name: "Stop" })).toBeVisible();

  await say(page, "lead", "also this");
  await expect(page.getByText("Reply 2.")).toBeVisible();
  await expect(calls.filter({ hasText: "In background" })).toHaveCount(2);

  // Reopened during the turn: nothing twice.
  await page.reload();
  await expect(calls).toHaveCount(2);
  await expect(toolLines).toHaveCount(0);
  await expect(calls.filter({ hasText: "In background" })).toHaveCount(2);
  await expect(calls.first()).toContainText("#1");
  await expect(page.getByText("Answer expected from left, right")).toBeVisible();
  await expect(page.locator(".user")).toHaveText(["go", "also this"]);
  await expect(page.getByText("Reply 1.")).toHaveCount(1);
  await expect(page.getByText("Reply 2.")).toHaveCount(1);

  // The permission of a bot shown above the message can be answered.
  await model.release("left");
  const request = page.getByRole("dialog", { name: "Your permission is needed" });
  await expect(request).toContainText("left.txt");
  await request.getByRole("button", { name: "Allow" }).click();
  await expect(request).toBeHidden();
  await expect(calls).toHaveCount(2);
  await capture(page, info, "waiting");

  await model.release("right");
  await expect(calls.filter({ hasText: "In background" })).toHaveCount(1);
  await expect(page.getByText("Answer expected from left")).toBeVisible();
  await model.release("left");
  await expect(calls.filter({ hasText: "In background" })).toHaveCount(0);
  await expect(page.getByText(/Answer expected/)).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Stop" })).toHaveCount(0);

  await calls.first().click();
  const first = page.locator(".cartouche.collab").first();
  await expect(first.locator(".drawer").getByRole("paragraph").filter({ hasText: "left found it." })).toBeVisible();
  await expect(first.getByText("sent to left")).toHaveCount(0);
  await calls.first().click();
  await capture(page, info, "answered");

  await page.reload();
  await expect(calls).toHaveCount(2);
  await expect(calls.filter({ hasText: "In background" })).toHaveCount(0);
  await expect(calls.first()).toContainText("#1");
  await expect(calls).toHaveCount(2);
  await expect(toolLines).toHaveCount(0);
  await expect(page.locator(".user")).toHaveText(["go", "also this"]);
  await calls.first().click();
  await expect(first.locator(".drawer").getByRole("paragraph").filter({ hasText: "left found it." })).toBeVisible();
  model.close();
});
