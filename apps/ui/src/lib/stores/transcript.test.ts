import { describe, expect, it } from "vitest";
import type { Event } from "../proto/Event";
import type { Message } from "../proto/Message";
import { status } from "../../routes/chat/tools";
import {
  answered,
  apply,
  awaited,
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

describe("background asks", () => {
  const launch = (id: number, callId: string, ticket: number, bot: string): Event[] => [
    {
      type: "tool_call_requested",
      id,
      call: { id: callId, name: "ask", arguments: { bot, question: "q", wait: false } },
    },
    { type: "ask_sent", id, call_id: callId, ticket, bot },
    {
      type: "tool_result",
      id,
      call_id: callId,
      content: `#${ticket} sent to ${bot}; its answer will come to you`,
      is_error: false,
    },
  ];
  const answer = (id: number, callId: string, ticket: number, content: string, bad = false) =>
    ({
      type: "ask_answered",
      id,
      call_id: callId,
      ticket,
      bot: "x",
      content,
      is_error: bad,
    }) as Event;
  const inside = (id: number, callId: string, event: Event): Event => ({
    type: "delegated",
    id,
    call_id: callId,
    bot: "x",
    event,
  });
  const start: Event[] = [
    { type: "user_message", text: "go" },
    { type: "message_start", id: 1, bot: "lead" },
    ...launch(1, "a", 1, "x"),
    ...launch(1, "b", 2, "y"),
    inside(1, "a", { type: "message_start", id: 1, bot: "x" }),
    inside(1, "a", { type: "delta", id: 1, text: "look" }),
  ];
  const meanwhile: Event[] = [
    { type: "user_message", text: "also" },
    { type: "absorbed", id: 1, count: 1 },
  ];
  const tool = (t: { items: unknown[] }, piece: number, i = 0) =>
    turn(t, piece).blocks[i] as ToolBlock;

  it("stays in the background on its ticket, then has its answer", () => {
    const t = play(start);
    expect(tool(t, 1)).toMatchObject({ background: { ticket: 1 } });
    expect(status(tool(t, 1), true)).toBe("background");
    expect(awaited(t)).toEqual(["x", "y"]);
    apply(t, answer(1, "a", 1, "found"));
    expect(status(tool(t, 1), true)).toBe("done");
    expect(tool(t, 1).delegated?.status).toBe("done");
    expect(awaited(t)).toEqual(["y"]);
    apply(t, answer(1, "b", 2, "broke", true));
    expect(status(tool(t, 1, 1), true)).toBe("failed");
    expect(t.items.map((i) => i.kind)).toEqual(["user", "turn"]);
  });

  it("goes on above a message read while the bots work", () => {
    const t = play([...start, ...meanwhile]);
    expect(t.items.map((i) => i.kind)).toEqual(["user", "turn", "user", "turn"]);
    expect(tool(t, 1).delegated?.status).toBe("running");
    expect(status(tool(t, 1), false)).toBe("background");
    play(
      [
        inside(1, "a", { type: "delta", id: 1, text: "ing" }),
        inside(1, "a", call(1, "n", "write")),
        inside(1, "a", ask(1, "n")),
      ],
      t,
    );
    expect(turn(t).blocks).toEqual([]);
    expect(tool(t, 1).delegated?.blocks[0]).toMatchObject({ text: "looking" });
    expect(pendingPermissions(t)).toMatchObject([{ callId: "n", bot: "x" }]);
    expect(awaited(t)).toEqual(["x", "y"]);
    apply(t, answer(1, "a", 1, "found"));
    expect(tool(t, 1).background?.answer?.content).toBe("found");
    expect(turn(t).blocks).toEqual([]);
    expect(pendingPermissions(t)).toEqual([]);
  });

  it("ends every part of the turn with it", () => {
    const ends: Event[] = [
      end(1),
      { type: "cancelled", id: 1 },
      { type: "error", message: "boom" },
      { type: "passed", id: 1 },
    ];
    for (const last of ends) {
      const t = play([...start, inside(1, "a", ask(1, "n")), ...meanwhile, last]);
      expect(pendingPermissions(t)).toEqual([]);
      expect(tool(t, 1).delegated?.status).not.toBe("running");
      expect(status(tool(t, 1), false)).toBe("stopped");
      expect(awaited(t)).toEqual([]);
    }
  });

  it("shows a stopped bot as stopped, not failed", () => {
    const t = play([...start, answer(1, "a", 1, "stopped before answering", true)]);
    expect(status(tool(t, 1), true)).toBe("stopped");
    expect(tool(t, 1).delegated?.status).toBe("cancelled");
  });

  it("leaves finished turns alone when ids come back", () => {
    const t = play([...start, ...meanwhile, answer(1, "a", 1, "old"), end(1)]);
    const before = JSON.stringify(t.items);
    play(
      [
        { type: "user_message", text: "again" },
        { type: "message_start", id: 1, bot: "lead" },
        ...launch(1, "a", 1, "z"),
        answer(1, "a", 1, "new"),
        end(1),
      ],
      t,
    );
    expect(JSON.stringify(t.items.slice(0, 4))).toBe(before);
  });

  it("duplicates nothing replayed to a view that reopens", () => {
    const nested = [inside(1, "a", call(1, "n", "write")), inside(1, "a", ask(1, "n"))];
    const previous = play([...start, ...nested, ...meanwhile]);
    const fresh = fromHistory("lead", []);
    carryOver(previous, fresh);
    const before = fresh.items.length;
    play(
      [
        ...launch(1, "a", 1, "x"),
        ...launch(1, "b", 2, "y"),
        ...nested.map((e) => e),
        { type: "delta", id: 1, text: "Waiting." },
      ],
      fresh,
    );
    expect(fresh.items).toHaveLength(before);
    expect(turn(fresh, 1).blocks).toHaveLength(2);
    expect(tool(fresh, 1).delegated?.blocks).toHaveLength(2);
    expect(turn(fresh).blocks).toMatchObject([{ kind: "text" }]);
    expect(pendingPermissions(fresh)).toHaveLength(1);
  });

  it("replays an answer given while the view was away, on the same block", () => {
    const opened = play([
      { type: "user_message", text: "go" },
      { type: "message_start", id: 1, bot: "lead" },
      ...launch(1, "a", 1, "x"),
    ]);
    expect(awaited(opened)).toEqual(["x"]);
    const fresh = fromHistory("lead", []);
    carryOver(opened, fresh);
    const before = fresh.items.length;
    play([...launch(1, "a", 1, "x"), answer(1, "a", 1, "found")], fresh);
    expect(fresh.items).toHaveLength(before);
    expect(turn(fresh).blocks).toHaveLength(1);
    expect(status(turn(fresh).blocks[0] as ToolBlock, true)).toBe("done");
    expect((turn(fresh).blocks[0] as ToolBlock).background?.answer?.content).toBe("found");
    expect(awaited(fresh)).toEqual([]);
  });

  it("is built from the replay alone by a new window", () => {
    const t = play([...launch(1, "a", 1, "x")], empty("lead"));
    expect(status(tool(t, 0), true)).toBe("background");
    expect(t.running).toBe(true);
  });

  it("puts an answer of the history on its ask, even read later", () => {
    const asked = (id: string, bot: string): Message["content"][number] => ({
      type: "tool_call",
      id,
      name: "ask",
      arguments: { bot, question: "q", wait: false },
    });
    const sent = (id: string, n: number): Message["content"][number] => ({
      type: "tool_result",
      call_id: id,
      content: `#${n} sent to x; its answer will come to you`,
      is_error: false,
    });
    const answered = (id: string, n: number, content: string): Message["content"][number] => ({
      type: "answer",
      call_id: id,
      ticket: n,
      bot: "x",
      content,
      is_error: false,
    });
    const t = fromHistory("lead", [
      { role: "user", content: [{ type: "text", text: "go" }] },
      { role: "assistant", content: [asked("a", "x"), asked("b", "y"), asked("c", "z")] },
      {
        role: "tool",
        content: [sent("a", 1), sent("b", 2), sent("c", 3), { type: "text", text: "also" }],
      },
      { role: "assistant", content: [{ type: "text", text: "ok" }] },
      { role: "tool", content: [answered("a", 1, "one")] },
      { role: "assistant", content: [{ type: "text", text: "got one" }] },
      { role: "user", content: [{ type: "text", text: "next" }] },
    ]);
    expect(t.items.map((i) => i.kind)).toEqual(["user", "turn", "user", "turn", "user"]);
    expect(status(tool(t, 1), false)).toBe("done");
    expect(status(tool(t, 1, 1), false)).toBe("stopped");
    expect(turn(t, 3).blocks.map((b) => b.kind)).toEqual(["text", "text"]);
    // Answers stored after a message add no empty reply.
    const late = fromHistory("lead", [
      { role: "assistant", content: [asked("a", "x")] },
      { role: "tool", content: [sent("a", 1), { type: "text", text: "stop" }] },
      { role: "tool", content: [answered("a", 1, "one")] },
    ]);
    expect(late.items.map((i) => i.kind)).toEqual(["turn", "user"]);
    expect(status(tool(late, 0), false)).toBe("done");
  });
});
