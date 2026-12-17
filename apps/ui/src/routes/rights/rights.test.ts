import { describe, expect, it } from "vitest";
import type { BotDetails } from "../../lib/proto/BotDetails";
import type { BotSpec } from "../../lib/proto/BotSpec";
import { blankSpec, TOOLS } from "../bots/form";
import { Rights, type Api } from "./rights.svelte";

const spec = (name: string, more: Partial<BotSpec> = {}): BotSpec => ({
  ...blankSpec(),
  name,
  provider: "mock",
  model: "m",
  max_tokens: 9,
  ...more,
});

/** A server in memory; `log` shows the order of the calls. */
function server(...bots: (BotDetails | BotSpec)[]) {
  const stored = new Map<string, BotDetails>(
    bots.map((b) => {
      const d = "spec" in b ? b : { spec: b, project: false };
      return [d.spec.name, d];
    }),
  );
  const log: string[] = [];
  const broken = new Set<string>();
  let running = 0;
  const call = async <T>(name: string, result: () => T) => {
    expect(running++).toBe(0);
    await new Promise((done) => setTimeout(done, 1));
    running--;
    log.push(name);
    return result();
  };
  const api: Api = {
    get: (bot) =>
      call(`get ${bot}`, () => {
        const details = stored.get(bot);
        if (!details) throw new Error(`no bot ${bot}`);
        return structuredClone(details);
      }),
    update: (next) =>
      call(`update ${next.name}`, () => {
        if (broken.has(next.name)) throw new Error("disk full");
        const details = { spec: structuredClone(next), project: false };
        stored.set(next.name, details);
        return details;
      }),
  };
  const of = (bot: string) => stored.get(bot)!.spec;
  return { api, log, broken, stored, of };
}

async function open(...bots: (BotDetails | BotSpec)[]) {
  const fake = server(...bots);
  const rights = new Rights(fake.api);
  const names = [...fake.stored.keys()];
  await rights.load(names);
  fake.log.length = 0;
  return { ...fake, rights, names };
}

describe("Rights", () => {
  it("reads the bot again and changes only that tool", async () => {
    const { rights, stored, of, log } = await open(spec("a"));
    // Changed elsewhere since the page was opened.
    stored.set("a", { spec: spec("a", { model: "other" }), project: false });
    await rights.set("a", "shell", false);
    expect(log).toEqual(["get a", "update a"]);
    const tools = TOOLS.filter((t) => t !== "shell");
    expect(of("a")).toEqual(spec("a", { model: "other", tools }));
    expect(rights.allows("a", "shell")).toBe(false);
  });

  it("chains quick clicks, losing none", async () => {
    const { rights, of, log } = await open(spec("a"));
    const clicks = [
      rights.set("a", "shell", false),
      rights.set("a", "read", false),
      rights.set("a", "create_bots", true),
      rights.set("a", "shell", true),
      rights.set("a", "shell", false),
    ];
    // Shown at once, before anything is saved.
    expect(rights.allows("a", "shell")).toBe(false);
    expect(rights.allows("a", "read")).toBe(false);
    await clicks[0];
    expect(rights.allows("a", "shell")).toBe(false);
    await Promise.all(clicks);
    expect(of("a").tools).not.toContain("shell");
    expect(of("a").tools).not.toContain("read");
    expect(of("a").can_create_bots).toBe(true);
    expect(log.length).toBe(10);
  });

  it("puts the box back after a failure and keeps the error", async () => {
    const { rights, broken } = await open(spec("a"));
    broken.add("a");
    await rights.set("a", "shell", false);
    expect(rights.allows("a", "shell")).toBe(true);
    expect(rights.failures).toMatchObject([{ bot: "a", right: "shell" }]);
    broken.clear();
    await rights.set("a", "shell", false);
    expect(rights.failures).toEqual([]);
  });

  it("writes an empty list when the last tool is cut", async () => {
    const { rights, of } = await open(spec("a", { tools: ["read"] }));
    await rights.set("a", "read", false);
    expect(of("a").tools).toEqual([]);
  });

  it("leaves a project's bot, an unreadable one and a child's creation alone", async () => {
    const { rights, log, names } = await open(
      { spec: spec("p", { tools: [] }), project: true },
      spec("c", { parent: "a" }),
    );
    await rights.load(["gone"]);
    log.length = 0;
    expect(rights.details.gone).toBeNull();
    expect(rights.failures).toMatchObject([{ bot: "gone", right: null }]);
    await rights.set("p", "read", true);
    await rights.set("gone", "read", true);
    await rights.set("c", "create_bots", true);
    expect(log).toEqual([]);
    expect(rights.all(names, "create_bots")).toBeNull();
    // Only the child counts in "All": the project's bot does not.
    expect(rights.all(names, "read")).toBe("on");
  });

  it("changes a tool everywhere, going past a failure", async () => {
    const { rights, of, broken, names } = await open(
      spec("a", { tools: [] }),
      spec("b"),
      spec("c", { tools: [] }),
    );
    expect(rights.all(names, "read")).toBe("mixed");
    broken.add("a");
    await rights.setAll(names, "read", true);
    expect(of("c").tools).toEqual(["read"]);
    expect(rights.all(names, "read")).toBe("mixed");
    expect(rights.failures).toMatchObject([{ bot: "a", right: "read" }]);
    broken.clear();
    await rights.setAll(names, "read", false);
    expect(rights.all(names, "read")).toBe("off");
  });
});
