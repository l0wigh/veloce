import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Event } from "../proto/Event";
import type { Message } from "../proto/Message";
import type { TaskInfo } from "../proto/TaskInfo";
import { status } from "../../routes/chat/tools";
import {
  answered,
  apply,
  awaited,
  empty,
  follow,
  fromHistory,
  type Item,
  lastReply,
  pendingPermissions,
  type ToolBlock,
  type Turn,
} from "./transcript";

// The durations of consulted bots read the clock: it stays still.
beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1_700_000_000_000);
});
afterEach(() => vi.useRealTimers());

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

  it("shows the reasoning before the text it led to, even when stored after it", () => {
    const t = fromHistory("coder", [
      { role: "user", content: [{ type: "text", text: "why" }] },
      {
        role: "assistant",
        content: [
          { type: "text", text: "Because." },
          { type: "reasoning", text: "thinking", signature: null, redacted: null },
        ],
      },
    ]);
    expect(turn(t).blocks.map((b) => b.kind)).toEqual(["reasoning", "text"]);
  });

  it("is followed by the replay of the running turn as a window from the start saw it", () => {
    const running = (pieces: string[]): Event[] => [
      { type: "user_message", text: "more" },
      { type: "message_start", id: 2, bot: "coder" },
      ...pieces.map((text): Event => ({ type: "delta", id: 2, text })),
      call(2, "b"),
      ask(2, "b"),
    ];
    const fromStart = play(running(["Su", "re"]), fromHistory("coder", history));
    // The server merged the pieces.
    const arriving = play(running(["Sure"]), fromHistory("coder", history));
    expect(arriving).toEqual(fromStart);
    expect(arriving.items.map((i) => i.kind)).toEqual(["user", "turn", "user", "turn"]);
    expect(pendingPermissions(arriving)).toHaveLength(1);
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

  it("shows the exchange with a bot that had said nothing when the turn ended", () => {
    const history: Message[] = [
      { role: "user", content: [{ type: "text", text: "go" }] },
      {
        role: "assistant",
        content: [
          { type: "tool_call", id: "a", name: "ask", arguments: { bot: "x", question: "look", wait: false } },
        ],
      },
      {
        role: "tool",
        content: [
          { type: "tool_result", call_id: "a", content: "#1 sent to x; its answer will come", is_error: false },
        ],
      },
      { role: "assistant", content: [{ type: "text", text: "on it" }] },
    ];
    const task = (more: Partial<TaskInfo>): TaskInfo[] => [
      { id: 1, conversation: 1, caller: "lead", target: "x", kind: "ask", state: "running", created: 1, ...more },
    ];
    const read = () => fromHistory("lead", history);
    // Reopened while it works, then over.
    const t = read();
    follow(t, task({}));
    expect(tool(t, 1).delegated).toMatchObject({ bot: "x", status: "running", blocks: [] });
    const done = task({ state: "done", result: "found", is_error: false, ended: 5 });
    follow(t, done);
    const child = { bot: "x", status: "done", blocks: [{ kind: "text", text: "found" }] };
    expect(tool(t, 1).delegated).toMatchObject(child);
    // Reopened once it is over.
    const late = read();
    follow(late, done);
    expect(tool(late, 1).delegated).toMatchObject(child);
  });

  it("follows a ticket once its turn is over", () => {
    const task = (state: TaskInfo["state"], more: Partial<TaskInfo> = {}): TaskInfo[] => [
      { id: 1, conversation: 1, caller: "lead", target: "x", kind: "ask", state, created: 1, ...more },
    ];
    const over = () => play([...start, end(1)]);
    const t = over();
    expect(status(tool(t, 1), false)).toBe("stopped");
    follow(t, task("running"));
    expect(status(tool(t, 1), false)).toBe("background");
    // `y` has no ticket here: it stays as the end of the turn left it.
    expect(status(tool(t, 1, 1), false)).toBe("stopped");
    follow(t, task("done", { result: "found", is_error: false, ended: 5 }));
    expect(status(tool(t, 1), false)).toBe("done");
    expect(tool(t, 1).background!.answer).toEqual({ content: "found", isError: false });

    for (const state of ["stopped", "interrupted"] as const) {
      const cut = over();
      follow(cut, task("running"));
      follow(cut, task(state));
      expect(status(tool(cut, 1), false)).toBe("stopped");
    }
    // While the turn runs, its events tell it.
    const live = play(start);
    follow(live, task("done", { result: "found" }));
    expect(tool(live, 1).background!.answer).toBeUndefined();
  });

  it("expects a subagent by its own name", () => {
    const t = play([
      {
        type: "tool_call_requested",
        id: 1,
        call: { id: "s", name: "subagent", arguments: { task: "look", wait: false } },
      },
      { type: "ask_sent", id: 1, call_id: "s", ticket: 1, bot: "dev#1" },
      {
        type: "tool_result",
        id: 1,
        call_id: "s",
        content: "#1 sent to dev#1; its answer will come to you",
        is_error: false,
      },
    ]);
    expect(awaited(t)).toEqual(["dev#1"]);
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

  it("shows the same from a replay with merged pieces", () => {
    const delta = (text: string): Event => ({ type: "delta", id: 1, text });
    const answered = answer(1, "a", 1, "found");
    const fromStart = play(
      [...start, inside(1, "b", delta("o")), inside(1, "a", delta("ing")), inside(1, "b", delta("k"))],
      empty("lead"),
    );
    play([...meanwhile, answered], fromStart);
    // The journal joins the pieces of one bot past those of another.
    const arriving = play(
      [...start, inside(1, "b", delta("ok")), inside(1, "a", delta("ing"))],
      empty("lead"),
    );
    play([...meanwhile, answered], arriving);
    expect(arriving).toEqual(fromStart);
    expect(awaited(arriving)).toEqual(["y"]);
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

describe("a new step after a result", () => {
  const delta = (text: string): Event => ({ type: "delta", id: 1, text });
  const sent: Event[] = [
    { type: "message_start", id: 1, bot: "nova" },
    { type: "tool_call_requested", id: 1, call: { id: "a", name: "shell", arguments: {} } },
    { type: "ask_sent", id: 1, call_id: "a", ticket: 1, bot: "", command: "make" },
    { type: "tool_result", id: 1, call_id: "a", content: "#1", is_error: false },
  ];
  const result: Event = {
    type: "ask_answered",
    id: 1,
    call_id: "a",
    ticket: 1,
    bot: "",
    content: "ok",
    is_error: false,
    command: "make",
  };
  const texts = (t: { items: unknown[] }) =>
    t.items.flatMap((i) =>
      (i as Turn).kind === "turn"
        ? (i as Turn).blocks.flatMap((b) => (b.kind === "text" ? [b.text] : []))
        : [],
    );

  it("starts its own text, the one before left whole", () => {
    // The server holds a result back until the text being written is over.
    const t = play([...sent, delta("Let me "), delta("see."), result, delta("Re"), delta("sult")]);
    expect(texts(t)).toEqual(["Let me see.", "Result"]);
  });

  it("does so when the call is above a message read since", () => {
    const t = play([
      ...sent,
      { type: "user_message", text: "also" },
      { type: "absorbed", id: 1, count: 1 },
      delta("Noted."),
      result,
      delta("Result"),
    ]);
    expect(texts(t)).toEqual(["Noted.", "Result"]);
  });

  it("does so inside a consulted bot", () => {
    const inside = (event: Event): Event => ({
      type: "delegated",
      id: 1,
      call_id: "x",
      bot: "nova",
      event,
    });
    const t = play([
      { type: "tool_call_requested", id: 1, call: { id: "x", name: "ask", arguments: {} } },
      ...[...sent, delta("Wait."), result, delta("Done.")].map(inside),
    ]);
    const child = (turn(t).blocks[0] as ToolBlock).delegated!;
    expect(texts({ items: [child] })).toEqual(["Wait.", "Done."]);
  });
});

describe("background commands", () => {
  const args = { command: "make", wait: false };
  const content = "#1 started in the background; its result will come to you";
  const stopped = "stopped before its end, after 2 s\n";

  it("shows its ticket, then its result, live and from the history", () => {
    const events: Event[] = [
      { type: "message_start", id: 1, bot: "coder" },
      { type: "tool_call_requested", id: 1, call: { id: "a", name: "shell", arguments: args } },
      { type: "ask_sent", id: 1, call_id: "a", ticket: 1, bot: "", command: "make" },
      { type: "tool_result", id: 1, call_id: "a", content, is_error: false },
    ];
    const live = play(events);
    expect(awaited(live)).toEqual([{ command: 1 }]);
    const answered = { call_id: "a", ticket: 1, bot: "", content: stopped, is_error: true };
    apply(live, { type: "ask_answered", id: 1, command: "make", ...answered });
    expect(awaited(live)).toEqual([]);
    const stored = fromHistory("coder", [
      { role: "assistant", content: [{ type: "tool_call", id: "a", name: "shell", arguments: args }] },
      { role: "tool", content: [{ type: "tool_result", call_id: "a", content, is_error: false }] },
      { role: "tool", content: [{ type: "answer", command: "make", ...answered }] },
    ]);
    for (const t of [live, stored]) {
      const block = turn(t).blocks[0] as ToolBlock;
      expect(block.background).toMatchObject({ ticket: 1, answer: { content: stopped } });
    }
  });

  it("does not take the output of a command waited for as a ticket", () => {
    const t = fromHistory("coder", [
      { role: "assistant", content: [{ type: "tool_call", id: "a", name: "shell", arguments: { command: "x" } }] },
      { role: "tool", content: [{ type: "tool_result", call_id: "a", content, is_error: false }] },
    ]);
    expect((turn(t).blocks[0] as ToolBlock).background).toBeUndefined();
  });
});

describe("exchanges with other bots after a reload", () => {
  const under = (id: number, callId: string, bot: string, event: Event): Event => ({
    type: "delegated",
    id,
    call_id: callId,
    bot,
    event,
  });
  /** What the bot `x` did for the call `c`, with a call of its own to `y` inside. */
  const exchange = (): Event[] => {
    const inner = under(1, "d", "y", { type: "delta", id: 1, text: "from y" });
    return [
      under(1, "c", "x", { type: "message_start", id: 1, bot: "x" }),
      under(1, "c", "x", { type: "reasoning_delta", id: 1, text: "think" }),
      under(1, "c", "x", call(1, "d", "ask")),
      under(1, "c", "x", inner),
      under(1, "c", "x", { type: "tool_result", id: 1, call_id: "d", content: "from y", is_error: false }),
      under(1, "c", "x", { type: "delta", id: 1, text: "answer of x" }),
      under(1, "c", "x", end(1)),
    ];
  };
  const history = (isError = false, content = "answer of x"): Message[] => [
    { role: "user", content: [{ type: "text", text: "go" }] },
    {
      role: "assistant",
      content: [{ type: "tool_call", id: "c", name: "ask", arguments: { bot: "x", question: "do it" } }],
    },
    { role: "tool", content: [{ type: "tool_result", call_id: "c", content, is_error: isError }] },
    { role: "assistant", content: [{ type: "text", text: "all done" }] },
  ];
  const trace = (events = exchange()) => ({
    call_id: "c",
    bot: "x",
    started_ms: 1000,
    ended_ms: 13_400,
    events,
  });
  const tool = (t: { items: unknown[] }) =>
    turn(t).blocks.find((b): b is ToolBlock => b.kind === "tool")!;
  /** Without what depends on the clock or on the key counter. */
  const plain = (value: unknown) =>
    JSON.parse(
      JSON.stringify(value, (k, v) =>
        ["key", "startedAt", "endedAt", "look"].includes(k) ? undefined : v,
      ),
    );

  it("gives the same turn as the events seen live", () => {
    const live = play([
      { type: "user_message", text: "go" },
      { type: "message_start", id: 1, bot: "coder" },
      call(1, "c", "ask"),
      ...exchange(),
    ]);
    const back = fromHistory("coder", history(), [trace()]);
    const [a, b] = [tool(live).delegated!, tool(back).delegated!];
    expect(b.blocks.map((x) => x.kind)).toEqual(["reasoning", "tool", "text"]);
    expect(plain(b)).toEqual(plain(a));
    expect(b.status).toBe("done");
    expect(b.blocks[1]).toMatchObject({ delegated: { bot: "y", blocks: [{ text: "from y" }] } });
  });

  it("takes its duration from the server, and measures it live", () => {
    const back = fromHistory("coder", history(), [trace()]);
    expect(tool(back).delegated).toMatchObject({ startedAt: 1000, endedAt: 13_400 });
    const live = play([
      { type: "user_message", text: "go" },
      { type: "message_start", id: 1, bot: "coder" },
      call(1, "c", "ask"),
      ...exchange().slice(0, 2),
    ]);
    const child = tool(live).delegated!;
    expect(child.startedAt).toBeTypeOf("number");
    expect(child.endedAt).toBeUndefined();
    apply(live, exchange().at(-1)!);
    expect(child.endedAt).toBeGreaterThanOrEqual(child.startedAt!);
  });

  it("dates a call under way by the server's start, not by the reload", () => {
    const live = play([
      { type: "user_message", text: "go" },
      { type: "message_start", id: 1, bot: "coder" },
      call(1, "c", "ask"),
    ]);
    live.started = { c: 5000 };
    for (const e of exchange().slice(0, 2)) apply(live, e);
    expect(tool(live).delegated!.startedAt).toBe(5000);
    // Without it, the time of the replay.
    const other = play([
      { type: "user_message", text: "go" },
      { type: "message_start", id: 1, bot: "coder" },
      call(1, "c", "ask"),
      ...exchange().slice(0, 2),
    ]);
    expect(tool(other).delegated!.startedAt).toBeGreaterThan(1_600_000_000_000);
  });

  it("keeps the bot's look of the time and ends a bot that never said it was done", () => {
    const look = { body: "#111111", accent: "#222222", eyes: "#333333", grid: [] };
    const cut = exchange().slice(0, 4);
    const back = fromHistory("coder", history(true, "boom"), [{ ...trace(cut), appearance: look }]);
    expect(tool(back).delegated).toMatchObject({ look, status: "error" });
  });

  it("makes a minimal turn for an ask kept without trace", () => {
    const back = fromHistory("coder", history());
    expect(tool(back).delegated).toMatchObject({
      bot: "x",
      status: "done",
      blocks: [{ kind: "text", text: "answer of x" }],
    });
    expect(tool(back).delegated!.startedAt).toBeUndefined();
    const failed = fromHistory("coder", history(true, "x failed"));
    expect(tool(failed).delegated).toMatchObject({ status: "error" });
  });

  it("leaves a refused call as the tool that it is", () => {
    const back = fromHistory("coder", history(true, "refused by the user"));
    expect(tool(back).delegated).toBeUndefined();
  });

  it("uses the answer of an ask that did not wait", () => {
    const h = history(false, "#1 sent to x; go on");
    h.splice(3, 0, {
      role: "tool",
      content: [{ type: "answer", call_id: "c", ticket: 1, bot: "x", content: "late", is_error: false }],
    });
    const back = fromHistory("coder", h);
    expect(tool(back).delegated).toMatchObject({ bot: "x", blocks: [{ text: "late" }] });
  });
});

describe("notes of the turns, read back", () => {
  const said = (role: "user" | "assistant", text: string): Message => ({
    role,
    content: [{ type: "text", text }],
  });
  const learned: Event = {
    type: "learned",
    id: 1,
    summary: "memory_save x",
    tool: "memory_save",
    subject: "x",
    result: "Saved",
  };
  const finished = { ...end(1), cost_usd: 0.25 } as Event;
  const history = [said("user", "a"), said("assistant", "one"), said("user", "b"), said("assistant", "two")];

  it("puts the usage line and the lesson on the turn their message belongs to", () => {
    const back = fromHistory("coder", history, [], [
      { message: 1, event: learned },
      { message: 1, event: finished },
      { message: 3, event: finished },
    ]);
    const [, first, , second] = back.items as Turn[];
    expect(first).toMatchObject({ status: "done", usage, costUsd: 0.25 });
    expect(first.blocks.map((b) => b.kind)).toEqual(["text", "learned"]);
    expect(second.blocks.map((b) => b.kind)).toEqual(["text"]);
    expect(second.usage).toEqual(usage);
  });

  it("does not celebrate what is read back, as it does live", () => {
    const back = fromHistory("coder", history, [], [{ message: 1, event: learned }]);
    const block = (back.items[1] as Turn).blocks[1];
    expect(block).toMatchObject({ kind: "learned", tool: "memory_save", subject: "x" });
    expect((block as { live?: boolean }).live).toBeFalsy();

    const live = play([
      { type: "user_message", text: "a" },
      { type: "message_start", id: 1, bot: "coder" },
      learned,
    ]);
    expect(turn(live).blocks.at(-1)).toMatchObject({ kind: "learned", live: true });
  });

  it("goes back to the turn when the note hangs on a message of the next one", () => {
    const back = fromHistory("coder", history, [], [{ message: 2, event: finished }]);
    expect((back.items[1] as Turn).usage).toEqual(usage);
    expect((back.items[3] as Turn).usage).toBeUndefined();
  });

  it("reads a history without notes, or with a note that has no message, as before", () => {
    for (const notes of [undefined, [], [{ message: 0, event: finished }]]) {
      const back = fromHistory("coder", history, [], notes);
      expect(back.items.map((i) => i.kind)).toEqual(["user", "turn", "user", "turn"]);
      expect((back.items[1] as Turn).usage).toBeUndefined();
    }
  });
});

describe("the goal nudges", () => {
  const nudge = { turn: 2, max_turns: 20, text: "Keep working toward the goal" };
  const asText = (text: string): Message => ({ role: "user", content: [{ type: "text", text }] });
  const said = (text: string): Message => ({ role: "assistant", content: [{ type: "text", text }] });
  const nudged: Message = { role: "user", content: [{ type: "goal_nudge", ...nudge }] };

  it("is a thin line from the history, never a message of the human", () => {
    const back = fromHistory("coder", [asText("migrate"), said("on it"), nudged, said("done one")]);
    expect(back.items.map((i) => i.kind)).toEqual(["user", "turn", "nudge", "turn"]);
    expect(back.items[2]).toMatchObject({ kind: "nudge", nudge });
    // A new turn follows it: the reply does not go on with the one above.
    expect((back.items[1] as Turn).blocks).toHaveLength(1);
    expect(back.items.filter((i) => i.kind === "user")).toHaveLength(1);
  });

  it("is a thin line from the live events, and keeps the conversation busy", () => {
    const t = empty("coder");
    apply(t, { type: "user_message", text: "migrate" });
    apply(t, { type: "message_start", id: 1, bot: "coder" });
    apply(t, end(1));
    apply(t, { type: "nudged", nudge });
    expect(t.items.map((i) => i.kind)).toEqual(["user", "turn", "nudge"]);
    expect(t.running).toBe(true);
    apply(t, { type: "message_start", id: 2, bot: "coder" });
    expect(t.items.map((i) => i.kind)).toEqual(["user", "turn", "nudge", "turn"]);
  });

  it("leaves the state of the goal to the conversation", () => {
    const t = empty("coder");
    apply(t, { type: "goal", goal: null });
    expect(t.items).toEqual([]);
  });
});
