// Two bots consulted in the same step. The trial provider asks for one tool at a
// time, so a small model service stands in for it.
import { existsSync } from "node:fs";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { join } from "node:path";
import { look, newConversation, say } from "./helpers";
import { DESKTOP, expect, test } from "./veloce";

type Call = [name: string, args: object];

function reply(model: string, after: boolean): { text: string } | { calls: Call[] } {
  if (after) return { text: `${model} is finished.` };
  if (model === "lead") {
    return {
      calls: ["left", "right"].map((bot) => ["ask", { bot, question: `write ${bot}` }]),
    };
  }
  return { calls: [["write", { path: `${model}.txt`, content: model }]] };
}

/** `asked`: the last message, as JSON. */
type Script = (model: string, asked: string) => { calls: Call[] };

async function service(script?: Script) {
  const server = createServer((request, response) => {
    if (request.url === "/v1/models") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ data: ["lead", "left", "right"].map((id) => ({ id })) }));
      return;
    }
    let body = "";
    request.on("data", (d) => (body += d));
    request.on("end", () => {
      const { model, messages } = JSON.parse(body);
      const after = messages.at(-1).role === "tool";
      const answer = script && !after ? script(model, JSON.stringify(messages.at(-1))) : reply(model, after);
      const delta =
        "text" in answer
          ? { content: answer.text }
          : {
              tool_calls: answer.calls.map(([name, args], index) => ({
                index,
                id: `${model}-${index}`,
                type: "function",
                function: { name, arguments: JSON.stringify(args) },
              })),
            };
      const finish_reason = "text" in answer ? "stop" : "tool_calls";
      response.writeHead(200, { "Content-Type": "text/event-stream" });
      response.write(`data: ${JSON.stringify({ choices: [{ delta }] })}\n\n`);
      const end = { choices: [{ delta: {}, finish_reason }] };
      response.end(`data: ${JSON.stringify(end)}\n\ndata: [DONE]\n\n`);
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`,
    close: () => server.close(),
  };
}

const spec = (name: string, tools: string, policy: string) =>
  `name = "${name}"\nprovider = "s"\nmodel = "${name}"\ntools = ${tools}\npolicy = "${policy}"\n`;

test("two consulted bots, each under its call, asking one after the other", async ({
  veloce,
  browsers,
}) => {
  const model = await service();
  await veloce.install(
    {
      lead: spec("lead", `["ask", "write"]`, "strict"),
      left: spec("left", `["write"]`, "strict"),
      right: spec("right", `["write"]`, "strict"),
    },
    `[providers.s]\nkind = "openai"\nbase_url = "${model.url}"\n`,
  );
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "lead");
  await say(page, "lead", "go");

  const request = page.getByRole("dialog", { name: "Your permission is needed" });
  const asking: string[] = [];
  for (let step = 0; step < 2; step++) {
    // Both bots are on screen while one of them waits.
    await expect(page.getByText("left was consulted")).toBeVisible();
    await expect(page.getByText("right was consulted")).toBeVisible();
    await look(page);
    const text = await request.innerText();
    const bot = text.includes("left.txt") ? "left" : "right";
    expect(asking).not.toContain(bot);
    asking.push(bot);
    await request.getByRole("button", { name: step ? "Allow" : "Deny" }).click();
    await expect(request.getByText(`${bot}.txt`, { exact: true })).toBeHidden();
  }

  await expect(page.getByText("lead is finished.")).toBeVisible();
  for (const [step, bot] of asking.entries()) {
    const consulted = page.locator(".cartouche.collab", { hasText: `${bot} was consulted` });
    await expect(consulted).toContainText(`${bot} is finished.`);
    await consulted.locator(":scope > button.row").click();
    await expect(consulted.locator(".drawer")).toContainText(`${bot}.txt`);
    await expect(consulted.locator(".drawer").getByText("Refused", { exact: true })).toHaveCount(
      step ? 0 : 1,
    );
    expect(existsSync(join(veloce.home, "veloce-work", `${bot}.txt`))).toBe(step === 1);
  }
  model.close();
});

test("one bot called in two threads at once, each with its name", async ({ veloce, browsers }) => {
  const model = await service((name, asked) => ({
    calls:
      name === "lead"
        ? ["login", "export"].map((thread) => [
            "ask",
            { bot: "left", thread, question: `write ${thread}` },
          ])
        : [["write", { path: `${/write (\w+)/.exec(asked)?.[1]}.txt`, content: name }]],
  }));
  await veloce.install(
    {
      lead: spec("lead", `["ask", "write"]`, "strict"),
      left: spec("left", `["write"]`, "strict"),
    },
    `[providers.s]\nkind = "openai"\nbase_url = "${model.url}"\n`,
  );
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "lead");
  await say(page, "lead", "go");

  // Both work at once: the second does not wait for the answer to the first.
  await expect(page.getByText("left · login was consulted")).toBeVisible();
  await expect(page.getByText("left · export was consulted")).toBeVisible();
  for (let step = 0; step < 2; step++) {
    const request = await look(page);
    const file = (await request.innerText()).includes("login.txt") ? "login.txt" : "export.txt";
    await request.getByRole("button", { name: "Deny" }).click();
    await expect(request).toBeHidden();
  }
  await expect(page.getByText("lead is finished.")).toBeVisible();
  // The same once read again from the history.
  await page.reload();
  await expect(page.getByText("left · login was consulted")).toBeVisible();
  await expect(page.getByText("left · export was consulted")).toBeVisible();
  model.close();
});
