// The scenario the durable tickets exist for, on a real server: work is given
// to a bot, the turn ends, another turn stops it, a restart does not play it
// again, a room stops at its ceiling, and a backup restored elsewhere has it all.
import { createServer, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test, Veloce } from "./veloce";

interface Task {
  id: number;
  state: string;
  result?: string;
}
type Call = [string, object];

const answer = (response: ServerResponse, text: string, calls: Call[] = []) => {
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
  const usage = { prompt_tokens: 1000, completion_tokens: 1000, total_tokens: 2000 };
  const end = { choices: [{ delta: {}, finish_reason: calls.length ? "tool_calls" : "stop" }] };
  response.writeHead(200, { "Content-Type": "text/event-stream" });
  for (const part of [{ choices: [{ delta }] }, end, { choices: [], usage }]) {
    response.write(`data: ${JSON.stringify(part)}\n\n`);
  }
  response.end("data: [DONE]\n\n");
};

/** `lead` does what the last message says; `x` answers only when let go. */
async function service() {
  const seen: string[] = [];
  const held: (() => void)[] = [];
  const server = createServer((request, response) => {
    if (request.url === "/v1/models") {
      response.writeHead(200, { "Content-Type": "application/json" });
      response.end(JSON.stringify({ data: [{ id: "lead" }, { id: "x" }] }));
      return;
    }
    let body = "";
    request.on("data", (d) => (body += d));
    request.on("end", () => {
      const { model, messages } = JSON.parse(body) as {
        model: string;
        messages: { role: string; content: unknown }[];
      };
      seen.push(model);
      if (model === "x") {
        held.push(() => answer(response, "found it"));
        return;
      }
      // The answers of the tickets come as messages too, beside the human's.
      const since = messages.findLastIndex((m) => m.role === "assistant") + 1;
      const text = JSON.stringify(messages.slice(since).filter((m) => m.role === "user"));
      if (text.includes("delegate")) {
        answer(response, "", [["ask", { bot: "x", question: "look", wait: false }]]);
      } else if (text.includes("stop #")) {
        const ticket = Number(/stop #(\d+)/.exec(text)![1]);
        answer(response, "", [["job", { ticket, stop: true }]]);
      } else answer(response, "ok");
    });
  });
  await new Promise<void>((done) => server.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/v1`,
    seen,
    held,
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

const spec = (name: string, tools: string) =>
  `name = "${name}"\nprovider = "s"\nmodel = "${name}"\ntools = ${tools}\npolicy = "yolo"\n`;

test("work given away outlives its turn, is stopped, survives a restart and a restore", async ({
  veloce,
}) => {
  const model = await service();
  const other = new Veloce();
  try {
    await veloce.install(
      { lead: spec("lead", `["ask"]`), x: spec("x", "[]") },
      `[providers.s]\nkind = "openai"\nbase_url = "${model.url}"\n`,
    );
    const { id } = await veloce.rpc<{ id: number }>("conversation.create", { bot: "lead" });
    const tasks = (from: Veloce = veloce) => from.rpc<Task[]>("task.list", { conversation: id });
    const states = async () => (await tasks()).map((t) => t.state);
    const idle = () =>
      expect
        .poll(async () => {
          const all = await veloce.rpc<{ conversation: number; state: string }[]>(
            "overview.subscribe",
          );
          return all.find((p) => p.conversation === id)?.state;
        })
        .toBe("idle");
    const say = async (text: string) => {
      const before = model.seen.filter((m) => m === "lead").length;
      await veloce.rpc("message.send", { conversation: id, text });
      await expect.poll(() => model.seen.filter((m) => m === "lead").length).toBeGreaterThan(before);
      await idle();
    };

    // The turn is over, the work goes on, and its answer is kept.
    await say("delegate");
    expect(await states()).toEqual(["running"]);
    await expect.poll(() => model.held.length).toBe(1);
    model.held.shift()!();
    await expect.poll(states).toEqual(["done"]);
    expect((await tasks())[0].result).toBe("found it");

    // Another turn stops the next one.
    await say("delegate");
    const second = (await tasks()).at(-1)!;
    expect(second.state).toBe("running");
    await say(`stop #${second.id}`);
    expect(await states()).toEqual(["done", "stopped"]);

    // A restart interrupts the third one, and plays nothing again.
    await say("delegate");
    await expect.poll(() => model.held.length).toBe(2);
    await veloce.stop();
    const calls = model.seen.length;
    await veloce.start();
    expect(await states()).toEqual(["done", "stopped", "interrupted"]);
    await new Promise((done) => setTimeout(done, 1500));
    expect(model.seen.length).toBe(calls);

    // Backed up, then restored on another installation.
    const file = join(veloce.root, "backup.json");
    const before = await tasks();
    await veloce.stop();
    await veloce.cli("export", file);
    mkdirSync(other.home, { recursive: true });
    await other.cli("import", "--yes", file);
    // Its own port: the address in the restored configuration is the other's.
    await other.install({}, `[providers.s]\nkind = "openai"\nbase_url = "${model.url}"\n`);
    expect(await tasks(other)).toEqual(before);
    expect(await other.rpc<unknown[]>("conversation.list")).toHaveLength(1);
    expect(model.seen.length).toBe(calls);
  } finally {
    await other.dispose();
    model.close();
  }
});

test("a room stops at its ceiling", async ({ veloce }) => {
  const model = await service();
  try {
    await veloce.install(
      { lead: spec("lead", "[]") },
      `[providers.s]\nkind = "openai"\nbase_url = "${model.url}"\n` +
        `[prices."s/lead"]\ninput = 1.0\noutput = 1.0\n`,
    );
    mkdirSync(join(veloce.data, "rooms"), { recursive: true });
    writeFileSync(join(veloce.data, "rooms", "r.toml"), `bots = ["lead"]\n`);
    // One call costs 2000 microdollars.
    writeFileSync(join(veloce.data, "spending.json"), JSON.stringify({ room_microusd: { r: 1000 } }));
    await veloce.cli("room", "run", "r", "--task", "hello");
    const calls = model.seen.length;
    expect(calls).toBeGreaterThan(0);
    const refused = await veloce.cli("room", "run", "r", "--task", "again").catch((e) => `${e.stdout}${e.stderr}`);
    expect(refused).toMatch(/limit|ceiling|cap/i);
    expect(model.seen.length).toBe(calls);
  } finally {
    model.close();
  }
});
