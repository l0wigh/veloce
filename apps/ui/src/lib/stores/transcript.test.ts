import { describe, expect, it } from "vitest";
import type { Event } from "../proto/Event";
import type { Message } from "../proto/Message";
import {
  answered,
  apply,
  carryOver,
  empty,
  fromHistory,
  type Item,
  lastReply,
  pendingPermissions,
  type ToolBlock,
  type Turn,
} from "./transcript";

const usage = { input_tokens: 1, output_tokens: 2, cache_read_tokens: 0, cache_write_tokens: 0 };
const end = (id: number): Event => ({ type: "message_end", id, usage, stop_reason: null });
const call = (id: number, callId: string, name = "run"): Event => ({
  type: "tool_call_requested",
  id,
  call: { id: callId, name, arguments: { command: "ls" } },
});
const ask = (id: number, callId: string): Event => ({
  type: "permission_asked",
  id,
  call_id: callId,
  summary: "run ls",
  reason: "not allowed yet",
  expires_at: 100,
});

function play(events: Event[], t = empty("coder")) {
  for (const e of events) apply(t, e);
  return t;
}
const turn = (t: { items: unknown[] }, i = -1) => t.items.at(i) as Turn;

describe("live events", () => {
  it("builds a turn", () => {
    const t = play([
      { type: "user_message", text: "hi" },
      { type: "message_start", id: 1, bot: "coder" },
      { type: "reasoning_delta", id: 1, text: "hm" },
      { type: "delta", id: 1, text: "Hel" },
      { type: "delta", id: 1, text: "lo" },
      call(1, "a"),
      { type: "judged", id: 1, call_id: "a", allowed: true, reason: "harmless" },
      { type: "tool_result", id: 1, call_id: "a", content: "ok", is_error: false },
      { type: "delta", id: 1, text: "Done." },
    ]);
    expect(t.running).toBe(true);
    apply(t, { ...end(1), cost_usd: 0.5 } as Event);
    expect(t.running).toBe(false);
    expect(t.items[0]).toMatchObject({ kind: "user", text: "hi" });
    expect(turn(t)).toMatchObject({ status: "done", costUsd: 0.5, bot: "coder" });
    expect(turn(t).blocks.map((b) => b.kind)).toEqual(["reasoning", "text", "tool", "text"]);
    expect(turn(t).blocks[1]).toMatchObject({ text: "Hello" });
    expect(turn(t).blocks[2]).toMatchObject({
      judged: { allowed: true },
      result: { content: "ok" },
    });
  });

  it("follows permissions until answered, without doubling them", () => {
    const t = play([call(1, "a"), ask(1, "a"), ask(1, "a")]);
    expect(pendingPermissions(t)).toMatchObject([{ callId: "a", bot: "coder", expiresAt: 100 }]);
    answered(t, "a");
    expect(pendingPermissions(t)).toEqual([]);
    apply(t, ask(1, "a"));
    expect(pendingPermissions(t)).toEqual([]);
  });

  it("nests what consulted bots do, however deep", () => {
    const wrap = (bot: string, event: Event): Event => ({ type: "delegated", id: 1, bot, event });
    const t = play([
      call(1, "a", "ask"),
      wrap("reviewer", { type: "message_start", id: 1, bot: "reviewer" }),
      wrap("reviewer", call(1, "b", "ask")),
      wrap("reviewer", wrap("ops", ask(1, "c"))),
    ]);
    const outer = turn(t).blocks[0] as ToolBlock;
    expect(outer.delegated?.bot).toBe("reviewer");
    const inner = outer.delegated?.blocks[0] as ToolBlock;
    expect(inner.delegated?.bot).toBe("ops");
    expect(pendingPermissions(t)).toMatchObject([{ callId: "c", bot: "ops" }]);

    apply(t, wrap("reviewer", end(1)));
    expect(outer.delegated?.status).toBe("done");
    expect(pendingPermissions(t)).toEqual([]);
    expect(t.running).toBe(true);
  });

  it("tells apart bots consulted at the same time by their call", () => {
    const wrap = (call_id: string, bot: string, event: Event): Event => ({
      type: "delegated",
      id: 1,
      call_id,
      bot,
      event,
    });
    const t = play([
      call(1, "a", "ask"),
      call(1, "b", "ask"),
      wrap("a", "x", { type: "delta", id: 1, text: "from x" }),
      wrap("b", "y", { type: "delta", id: 1, text: "from y" }),
      wrap("a", "x", ask(1, "c")),
    ]);
    const [first, second] = turn(t).blocks as ToolBlock[];
    expect(first.delegated).toMatchObject({ bot: "x" });
    expect(second.delegated).toMatchObject({ bot: "y" });
    expect(first.delegated?.blocks[0]).toMatchObject({ text: "from x" });
    expect(second.delegated?.blocks).toMatchObject([{ text: "from y" }]);
    expect(pendingPermissions(t)).toMatchObject([{ callId: "c", bot: "x" }]);
  });

  it("keeps a consulted bot whose call was missed", () => {
    const delegated: Event = {
      type: "delegated",
      id: 3,
      bot: "ops",
      event: { type: "delta", id: 3, text: "x" },
    };
    const t = play([delegated, delegated]);
    expect(turn(t).blocks).toHaveLength(1);
    expect(turn(t).blocks[0]).toMatchObject({ kind: "delegated", turn: { bot: "ops" } });
  });

  it("ends turns on cancel and error, and shows errors outside turns", () => {
    const t = play([{ type: "delta", id: 1, text: "a" }, { type: "cancelled", id: 1 }]);
    expect(turn(t).status).toBe("cancelled");
    play([{ type: "delta", id: 2, text: "b" }, { type: "error", message: "boom" }], t);
    expect(turn(t).status).toBe("error");
    expect(turn(t).blocks.at(-1)).toMatchObject({ kind: "error", message: "boom" });
    play([{ type: "error", message: "no key" }], t);
    expect(t.items.at(-1)).toMatchObject({ kind: "error", message: "no key" });
    expect(t.running).toBe(false);
  });

  it("drops the empty turn of a bot that passes", () => {
    const t = play([
      { type: "message_start", id: 1, bot: "coder" },
      { type: "passed", id: 1 },
    ]);
    expect(t.items).toEqual([]);
  });

  it("does not mix turns that reuse an id", () => {
    // Ids start again when the server reopens a session.
    const t = play([{ type: "delta", id: 1, text: "a" }, end(1), { type: "delta", id: 1, text: "b" }]);
    expect(t.items).toHaveLength(2);
  });
});

describe("history", () => {
  const history: Message[] = [
    { role: "user", content: [{ type: "text", text: "list" }] },
    {
      role: "assistant",
      content: [
        { type: "reasoning", text: "", signature: "s", redacted: null },
        { type: "tool_call", id: "a", name: "run", arguments: {} },
      ],
    },
    { role: "tool", content: [{ type: "tool_result", call_id: "a", content: "x", is_error: true }] },
    { role: "assistant", content: [{ type: "text", text: "Here." }] },
  ];

  it("groups an answer and its tools in one turn", () => {
    const t = fromHistory("coder", history);
    expect(t.items.map((i) => i.kind)).toEqual(["user", "turn"]);
    expect(turn(t).blocks).toMatchObject([
      { kind: "tool", result: { content: "x", isError: true } },
      { kind: "text", text: "Here." },
    ]);
  });

  it("keeps the running turn when reopened", () => {
    const before = fromHistory("coder", history);
    play([{ type: "user_message", text: "more" }, { type: "delta", id: 2, text: "Sure" }], before);
    const after = fromHistory("coder", history);
    carryOver(before, after);
    expect(after.items.map((i) => i.kind)).toEqual(["user", "turn", "user", "turn"]);
    apply(after, { type: "delta", id: 2, text: "!" });
    expect(turn(after).blocks).toEqual([{ kind: "text", text: "Sure!" }]);
    expect(new Set(after.items.map((i) => i.key)).size).toBe(4);
  });
});

describe("messages sent while working", () => {
  const sent = (text: string): Event => ({ type: "user_message", text });
  const result = (id: number, callId: string): Event => ({
    type: "tool_result",
    id,
    call_id: callId,
    content: "ok",
    is_error: false,
  });
  const before: Event[] = [
    sent("go"),
    { type: "message_start", id: 1, bot: "coder" },
    call(1, "a", "write"),
    sent("also this"),
  ];
  const kinds = (t: { items: { kind: string }[] }) => t.items.map((i) => i.kind);

  it("shows the message at once, then the rest of the reply below it", () => {
    const t = play(before);
    expect(kinds(t)).toEqual(["user", "turn", "user"]);
    play([result(1, "a"), { type: "absorbed", id: 1, count: 1 }, { type: "delta", id: 1, text: "ok" }], t);
    expect(kinds(t)).toEqual(["user", "turn", "user", "turn"]);
    expect(turn(t, 1).status).toBe("done");
    expect(turn(t).blocks).toEqual([{ kind: "text", text: "ok" }]);
    expect(lastReply(t)?.blocks.map((b) => b.kind)).toEqual(["tool", "text"]);
    play([end(1)], t);
    expect(t.running).toBe(false);
  });

  it("stays busy until the waiting messages have their turn", () => {
    const t = play([...before, sent("and that"), result(1, "a"), end(1)]);
    expect(t.running).toBe(true);
    play([{ type: "absorbed", id: 2, count: 1 }, { type: "message_start", id: 2, bot: "coder" }], t);
    expect(kinds(t)).toEqual(["user", "turn", "user", "user", "turn"]);
    play([end(2)], t);
    expect(t.running).toBe(false);
    expect(play([...before, { type: "cancelled", id: 1 }]).running).toBe(true);
  });

  it("reads them back from the history", () => {
    const t = fromHistory("coder", [
      { role: "user", content: [{ type: "text", text: "go" }] },
      { role: "assistant", content: [{ type: "tool_call", id: "a", name: "write", arguments: {} }] },
      {
        role: "tool",
        content: [
          { type: "tool_result", call_id: "a", content: "ok", is_error: false },
          { type: "text", text: "also this" },
        ],
      },
      { role: "assistant", content: [{ type: "text", text: "ok" }] },
    ]);
    expect(kinds(t)).toEqual(["user", "turn", "user", "turn"]);
    expect(lastReply(t)?.blocks.map((b) => b.kind)).toEqual(["tool", "text"]);
  });

  it("keeps the whole running reply when reopened", () => {
    const previous = play([...before, result(1, "a"), { type: "absorbed", id: 1, count: 1 }]);
    const fresh = empty("coder");
    carryOver(previous, fresh);
    expect(kinds(fresh)).toEqual(["user", "turn", "user", "turn"]);
  });
});

describe("attached files", () => {
  const id = "a".repeat(64);
  const image = { type: "image" as const, id, media_type: "image/png", name: "shot.png" };
  const text = (text: string) => ({ type: "text" as const, text });
  const line = (name: string) => text(`Attached file: /home/u/.cache/veloce/conv-1/${name} (12 bytes)`);
  const users = (t: { items: Item[] }) =>
    t.items.flatMap((i) => (i.kind === "user" ? [{ text: i.text, files: i.files }] : []));

  it("reads them from the history without their technical lines", () => {
    const t = fromHistory("atlas", [
      { role: "user", content: [text("look"), image, line("a_b.txt"), text("[attachment missing: c.txt]")] },
      { role: "user", content: [image] },
    ]);
    expect(users(t)).toEqual([
      {
        text: "look",
        files: [
          { id, name: "shot.png", image: true },
          { name: "a_b.txt", size: 12, image: false },
          { name: "c.txt", image: false, missing: true },
        ],
      },
      { text: "", files: [{ id, name: "shot.png", image: true }] },
    ]);
  });

  it("names them by their reference rather than by the line before it", () => {
    const file = { type: "file" as const, id, name: "mes notes.txt", media_type: "application/octet-stream", size: 12 };
    const sent = { id, name: "mes notes.txt", size: 12, image: false };
    const result = { type: "tool_result" as const, call_id: "1", content: "ok", is_error: false };
    const t = fromHistory("atlas", [
      // The second line has no reference: an older message.
      { role: "user", content: [text("look"), line("mes_notes.txt"), file, line("old.txt")] },
      { role: "assistant", content: [{ type: "tool_call", id: "1", name: "read", arguments: {} }] },
      // Its copy gone, the upload still there.
      { role: "tool", content: [result, text("more"), text("[attachment missing: mes_notes.txt]"), file] },
    ]);
    expect(users(t)).toEqual([
      { text: "look", files: [sent, { name: "old.txt", size: 12, image: false }] },
      { text: "more", files: [sent] },
    ]);
  });

  it("splits the messages read during a turn, each with its files", () => {
    const result = { type: "tool_result" as const, call_id: "1", content: "ok", is_error: false };
    const t = fromHistory("atlas", [
      { role: "user", content: [text("go")] },
      { role: "tool", content: [result, image, text("and this"), line("d.txt")] },
    ]);
    expect(users(t).slice(1)).toEqual([
      { text: "", files: [{ id, name: "shot.png", image: true }] },
      { text: "and this", files: [{ name: "d.txt", size: 12, image: false }] },
    ]);
  });

  it("takes them from the event, for the other windows", () => {
    const t = empty("atlas");
    apply(t, {
      type: "user_message",
      text: "",
      attachments: [{ id, name: "shot.png", media_type: "image/png", size: 5 }],
    });
    expect(users(t)).toEqual([{ text: "", files: [{ id, name: "shot.png", size: 5, image: true }] }]);
  });
});
