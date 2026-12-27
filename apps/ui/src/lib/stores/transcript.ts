// Turns the history and the events of one conversation into what the chat shows.
// Plain functions that mutate, so that they work on a `$state` object.
import type { TaskInfo } from "../proto/TaskInfo";
import type { Appearance } from "../proto/Appearance";
import type { ContentPart } from "../proto/ContentPart";
import type { Event } from "../proto/Event";
import type { FileChange } from "../proto/FileChange";
import type { JsonValue } from "../proto/serde_json/JsonValue";
import type { Message } from "../proto/Message";
import type { Note } from "../proto/Note";
import type { Nudge } from "../proto/Nudge";
import type { Question } from "../proto/Question";
import type { Reply } from "../proto/Reply";
import type { Trace } from "../proto/Trace";
import type { Usage } from "../proto/Usage";

export interface Permission {
  summary: string;
  reason: string;
  /** Unix time in seconds. */
  expiresAt?: number;
  /** `false` once answered, expired or the turn is over. */
  waiting: boolean;
}

export interface ToolBlock {
  kind: "tool";
  callId: string;
  name: string;
  args: JsonValue;
  result?: { content: string; isError: boolean };
  judged?: { allowed: boolean; reason: string };
  permission?: Permission;
  /** What the consulted bot did during this call. */
  delegated?: Turn;
  /**
   * What the call really changed in the working folder, as the server saw it.
   * Absent for an older history, and for the calls that changed nothing.
   */
  changed?: { files: FileChange[]; more: number; shared: boolean };
  /** An `ask` or `shell` that does not wait: `result` is only its ticket. */
  background?: {
    ticket: number;
    answer?: { content: string; isError: boolean };
    /** The turn ended without it. */
    over?: boolean;
  };
}

export type Block =
  | { kind: "text"; text: string }
  | { kind: "reasoning"; text: string }
  | ToolBlock
  /** A consulted bot whose call is not on screen. */
  | { kind: "delegated"; turn: Turn }
  | {
      kind: "learned";
      summary: string;
      tool?: string;
      subject?: string;
      result?: string;
      /** Received from the live stream, not read back: it may celebrate. */
      live?: boolean;
    }
  | { kind: "warning"; message: string }
  | { kind: "error"; message: string }
  | { kind: "compacted"; messages: number };

export interface Turn {
  kind: "turn";
  key: string;
  /** Id of the events; absent for a turn read from the history. */
  id?: number;
  bot: string;
  status: "running" | "done" | "cancelled" | "error";
  /** Old messages are being summarized: nothing else came since. */
  compacting?: boolean;
  blocks: Block[];
  usage?: Usage;
  stopReason?: string;
  costUsd?: number;
  costPartial?: boolean;
  /** Built from events, not from the history. */
  live?: boolean;
  /** Goes on below a message the bot read while working. */
  split?: boolean;
  /** A new step began: its text does not go on with the last block. */
  cut?: boolean;
  /** For a consulted bot: the named conversation it was called in, if not the usual one. */
  thread?: string;
  /** For a consulted bot: first event and end, in ms since the epoch. */
  startedAt?: number;
  endedAt?: number;
  /** How a consulted bot looked then, for when it no longer exists. */
  look?: Appearance;
}

/** A file of a user message. */
export interface SentFile {
  name: string;
  image: boolean;
  /** To load it: absent from the histories that only hold the line of a file. */
  id?: string;
  size?: number;
  /** Deleted from the server's cache since. */
  missing?: boolean;
}

/** The replies of the human to a series of `ask_user`, in place of a typed message. */
export interface Replied {
  callId: string;
  replies: Reply[];
}

export type Item =
  | { kind: "user"; key: string; text: string; files?: SentFile[]; live?: boolean; replied?: Replied; spoken?: boolean }
  | Turn
  /** The line that starts a turn of a goal: not a message of the human. */
  | { kind: "nudge"; key: string; nudge: Nudge }
  | { kind: "warning" | "error"; key: string; message: string };

export interface Transcript {
  /** Bot of the conversation, for turns whose start was missed. */
  bot: string;
  items: Item[];
  running: boolean;
  next: number;
  /** When calls to other bots began, as told by the server; by call id. */
  started?: Record<string, number>;
  /** The series of `ask_user` as the server understood them; by call id. */
  questions?: Record<string, Question[]>;
}

export function empty(bot = ""): Transcript {
  return { bot, items: [], running: false, next: 0 };
}

const key = (t: Transcript) => `i${t.next++}`;

function newTurn(t: Transcript, bot: string, id?: number): Turn {
  return { kind: "turn", key: key(t), id, bot, status: "running", blocks: [] };
}

/** The turn of the bot that `call` was made to. */
function calledTurn(t: Transcript, bot: string, call: ToolBlock): Turn {
  return { ...newTurn(t, bot), thread: threadOf(call.args) };
}

// The lines the server writes for the model (crates/veloce-core/src/attachments.rs).
const ATTACHED = /^Attached file: (?:\/|[A-Za-z]:\\|\\\\)(.*) \((\d+) bytes\)$/;
const MISSING = /^\[attachment missing: (.*)\]$/;

/** Adds the file of a part of a user message to `files`; `false` for typed text. */
function addFile(files: SentFile[], part: ContentPart, previous?: ContentPart): boolean {
  if (part.type === "file") {
    // The reference stands for the line before it.
    if (previous?.type === "text" && sentFile(previous)) files.pop();
    files.push({ id: part.id, name: part.name, size: part.size, image: false });
    return true;
  }
  const file = sentFile(part);
  if (file) files.push(file);
  return file !== null;
}

/** The file a part of a user message stands for, `null` for typed text. */
function sentFile(part: ContentPart): SentFile | null {
  if (part.type === "image") return { id: part.id, name: part.name, image: true };
  if (part.type !== "text") return null;
  const attached = ATTACHED.exec(part.text);
  if (attached) {
    const name = attached[1].split(/[\\/]/).pop()!;
    return { name, size: Number(attached[2]), image: false };
  }
  const missing = MISSING.exec(part.text);
  return missing ? { name: missing[1], image: false, missing: true } : null;
}

function userItem(t: Transcript, text: string, files: SentFile[]): Item & { kind: "user" } {
  return { kind: "user", key: key(t), text, ...(files.length ? { files } : {}) };
}

/**
 * Without the running turn: its events are replayed after it. `traces` give
 * back what the consulted bots did, through the path the live events take.
 */
export function fromHistory(
  bot: string,
  history: Message[],
  traces: Trace[] = [],
  notes: Note[] = [],
  questions: { call_id: string; questions: Question[] }[] = [],
): Transcript {
  const t = empty(bot);
  if (questions.length) t.questions = Object.fromEntries(questions.map((q) => [q.call_id, q.questions]));
  let turn: Turn | null = null;
  // The turn each message went into, for the notes that hang on it.
  const owners: (Turn | null)[] = [];
  for (const [index, message] of history.entries()) {
    owners[index] = null;
    // Sent while the tools ran, stored beside their results: each typed text
    // starts a message, the files that follow it are its own.
    const meanwhile: { text: string; files: SentFile[] }[] = [];
    if (message.role === "user") {
      const nudge = message.content.find((p) => p.type === "goal_nudge");
      if (nudge?.type === "goal_nudge") {
        const { type: _, ...line } = nudge;
        t.items.push({ kind: "nudge", key: key(t), nudge: line });
        turn = null;
        continue;
      }
      let text = "";
      const files: SentFile[] = [];
      message.content.forEach((part, i) => {
        if (!addFile(files, part, message.content[i - 1]) && part.type === "text") text += part.text;
      });
      const item = userItem(t, text, files);
      const replied = message.content.find((p) => p.type === "replies");
      // The text of the replies is for the model: they are drawn from the replies.
      if (replied?.type === "replies") {
        item.replied = { callId: replied.call_id, replies: replied.replies };
        item.text = replied.text;
      }
      if (message.content.some((p) => p.type === "spoken")) item.spoken = true;
      t.items.push(item);
      turn = null;
      continue;
    }
    // Answers alone show nothing where they are stored.
    if (!turn && message.content.every((p) => p.type === "answer")) {
      for (const part of message.content) {
        if (part.type !== "answer") continue;
        const tool = lastOpen(t, part.call_id);
        if (tool) tool.background!.answer = { content: part.content, isError: part.is_error };
      }
      continue;
    }
    if (!turn) {
      turn = newTurn(t, bot);
      turn.status = "done";
      t.items.push(turn);
    }
    // Some providers give the reasoning only at the end of the reply, so it is
    // stored after the text; it was thought first, and shows first, as live.
    const content =
      message.role === "assistant"
        ? [
            ...message.content.filter((p) => p.type === "reasoning"),
            ...message.content.filter((p) => p.type !== "reasoning"),
          ]
        : message.content;
    for (const [i, part] of content.entries()) {
      const sent = part.type === "text" || part.type === "image" || part.type === "file";
      if (message.role === "tool" && sent) {
        if (part.type === "text" && !sentFile(part)) {
          meanwhile.push({ text: part.text, files: [] });
        } else {
          if (!meanwhile.length) meanwhile.push({ text: "", files: [] });
          addFile(meanwhile.at(-1)!.files, part, message.content[i - 1]);
        }
      } else if (part.type === "text" && part.text) {
        turn.blocks.push({ kind: "text", text: part.text });
      } else if (part.type === "reasoning" && part.text) {
        turn.blocks.push({ kind: "reasoning", text: part.text });
      } else if (part.type === "tool_call") {
        turn.blocks.push({ kind: "tool", callId: part.id, name: part.name, args: part.arguments });
      } else if (part.type === "tool_result") {
        const tool = findTool(turn, part.call_id);
        if (!tool) continue;
        tool.result = { content: part.content, isError: part.is_error };
        const ticket = !part.is_error && ticketOf(tool, part.content);
        if (ticket) tool.background = { ticket: Number(ticket[1]) };
      } else if (part.type === "answer") {
        // Its ask may be above messages read since.
        const tool = lastOpen(t, part.call_id);
        if (tool) tool.background!.answer = { content: part.content, isError: part.is_error };
      }
    }
    owners[index] = turn;
    if (meanwhile.length) {
      turn.split = true;
      for (const { text, files } of meanwhile) t.items.push(userItem(t, text, files));
      turn = null;
    }
  }
  for (const trace of traces) replayTrace(t, trace);
  // Through `applyToTurn` only: what the live stream celebrates is flagged by `apply`.
  for (const note of notes) {
    // The note may hang on a message of the next turn, stored before it was kept.
    let at = note.message;
    while (at >= 0 && !owners[at]) at--;
    const owner = owners[at];
    if (!owner) continue;
    if (note.event.type === "files_changed") attach(t, owner, note.event);
    else applyToTurn(t, owner, note.event);
  }
  for (const item of t.items) if (item.kind === "turn") fabricate(t, item);
  for (const item of t.items) if (item.kind === "turn") settle(item);
  return t;
}

type FilesChanged = Extract<Event, { type: "files_changed" }>;

function record(tool: ToolBlock, { files, more, shared }: FilesChanged) {
  const before = tool.changed;
  tool.changed = {
    files: [...(before?.files ?? []), ...files],
    more: (before?.more ?? 0) + more,
    shared: shared || !!before?.shared,
  };
}

/** The call may be in an earlier part of the turn, or in an earlier turn than its note says. */
function attach(t: Transcript, from: Turn, event: FilesChanged) {
  for (let i = t.items.indexOf(from); i >= 0; i--) {
    const item = t.items[i]!;
    const tool = item.kind === "turn" && findTool(item, event.call_id);
    if (tool) return record(tool, event);
  }
}

/** The delegated events of a call, applied to the turn that made it. */
function replayTrace(t: Transcript, trace: Trace) {
  const turn = t.items.findLast(
    (i): i is Turn => i.kind === "turn" && !!findTool(i, trace.call_id),
  );
  const tool = turn && findTool(turn, trace.call_id);
  if (!turn || !tool) return;
  for (const event of trace.events) applyToTurn(t, turn, event);
  const child = tool.delegated;
  if (!child) return;
  // A bot stopped midway never says it is done.
  if (child.status === "running") finishAsked(child, tool);
  child.startedAt = trace.started_ms || undefined;
  child.endedAt = trace.ended_ms || undefined;
  child.look = trace.appearance;
}

/** How a call to a bot ended, when its own events do not tell. */
function finishAsked(child: Turn, tool: ToolBlock) {
  const answer = tool.background?.answer;
  if (answer) end(child, answer.isError ? "cancelled" : "done");
  else end(child, tool.result?.isError ? "error" : "done");
}

/**
 * A call to a bot without a trace (kept before traces existed) gets a minimal
 * turn, so that it shows like the others: the request, then the answer.
 */
function fabricate(t: Transcript, turn: Turn) {
  for (const block of turn.blocks) {
    if (block.kind !== "tool") continue;
    if (block.delegated) {
      conclude(block);
      continue;
    }
    if (!consults(block)) continue;
    const answer = block.background ? block.background.answer : block.result;
    // A call that was refused never reached the bot.
    if (!answer || (!block.background && answer.isError && REFUSED.test(answer.content))) continue;
    const child = calledTurn(t, consulted(turn, block), block);
    child.status = answer.isError ? "error" : "done";
    if (answer.content) child.blocks.push({ kind: "text", text: answer.content });
    block.delegated = child;
  }
}

const consults = (block: ToolBlock) => block.name === "ask" || block.name === "subagent";

/** The bot that a call of `turn` was made to. */
function consulted(turn: Turn, block: ToolBlock): string {
  const named = String(argument(block, "bot") ?? "");
  if (block.name === "ask" && named) return named;
  return SENT_TO.exec(block.result?.content ?? "")?.[1] ?? turn.bot;
}

// The results of a background `ask` and `shell` (crates/veloce-core/src/agent.rs).
const ASKED = /^#(\d+) sent to /;
const SENT_TO = /^#\d+ sent to ([^;]+);/;
const STARTED = /^#(\d+) started in the background/;

/** A subagent goes by `<bot>#<number>`: no bot name holds a `#`. */
export function copyOf(bot: string): { bot: string; n: string } | null {
  const found = /^(.*)#(\d+)$/.exec(bot);
  return found && { bot: found[1]!, n: found[2]! };
}

/** The named conversation an `ask` goes to; none for the usual one, or another tool. */
export function threadOf(args: JsonValue): string | undefined {
  if (args === null || typeof args !== "object" || Array.isArray(args)) return undefined;
  const { bot, thread } = args;
  return typeof bot === "string" && typeof thread === "string" && /^[\w-]{1,40}$/.test(thread)
    ? thread
    : undefined;
}

const argument = ({ args }: ToolBlock, name: string) =>
  args && typeof args === "object" && !Array.isArray(args) ? args[name] : undefined;

function ticketOf(tool: ToolBlock, result: string) {
  if (tool.name === "ask" || tool.name === "subagent") return ASKED.exec(result);
  // A command that was waited for may have written anything.
  if (tool.name === "shell" && argument(tool, "wait") === false) return STARTED.exec(result);
  return null;
}

/** What the server writes when the user or the rules refuse a call. */
export const REFUSED = /^refused by (the user|policy)/;

/** The last background call of this id still without answer. */
function lastOpen(t: Transcript, callId: string): ToolBlock | undefined {
  for (let i = t.items.length - 1; i >= 0; i--) {
    const item = t.items[i];
    if (item.kind !== "turn") continue;
    const tool = findTool(item, callId);
    if (tool) return isOpen(tool) ? tool : undefined;
  }
}

/** A background call whose answer is still to come. */
const isOpen = (block: ToolBlock) =>
  !!block.background && !block.background.answer && !block.background.over;

function findTool(turn: Turn, callId: string): ToolBlock | undefined {
  return turn.blocks.findLast((b): b is ToolBlock => b.kind === "tool" && b.callId === callId);
}

function append(turn: Turn, kind: "text" | "reasoning", text: string) {
  const last = turn.blocks.at(-1);
  if (last?.kind === kind && !turn.cut) last.text += text;
  else {
    turn.blocks.push({ kind, text });
  }
  turn.cut = false;
}

/** Nothing can be waited for once a turn is over. */
function end(turn: Turn, status: Turn["status"]) {
  turn.status = status;
  if (turn.startedAt !== undefined) turn.endedAt ??= Date.now();
  settle(turn);
}

/** `goingOn`: the turn goes on below, so do its background asks. */
function settle(turn: Turn, status = turn.status, goingOn = false) {
  for (const block of turn.blocks) {
    if (block.kind === "tool") {
      if (goingOn && isOpen(block)) continue;
      if (isOpen(block)) block.background!.over = true;
      if (block.permission) block.permission.waiting = false;
      if (block.delegated?.status === "running") end(block.delegated, status);
    } else if (block.kind === "delegated" && block.turn.status === "running") {
      end(block.turn, status);
    }
  }
}

/** The parts of the turn of `last` above it, left by the messages it read. */
function above(t: Transcript, last: Turn): Turn[] {
  const found: Turn[] = [];
  for (let i = t.items.indexOf(last) - 1; i >= 0; i--) {
    const item = t.items[i];
    if (item.kind !== "turn") continue;
    // Ids come back in later turns: only the parts that lead to this one.
    if (!item.split || item.id !== last.id) break;
    found.push(item);
  }
  return found;
}

/** A bot, by its name, or a command, by its ticket. */
export type Awaited = string | { command: number };

/** The bots and commands whose answer the running turn still expects. */
export function awaited(t: Transcript): Awaited[] {
  const turn = running(t);
  if (!turn) return [];
  const open = [...above(t, turn).reverse(), turn].flatMap((part) =>
    part.blocks.filter((b): b is ToolBlock => b.kind === "tool" && isOpen(b)),
  );
  const expected = open.map((block): Awaited =>
    block.name === "shell"
      ? { command: block.background!.ticket }
      : block.name === "subagent"
        ? (SENT_TO.exec(block.result?.content ?? "")?.[1] ?? "?")
        : String(argument(block, "bot") ?? "?"),
  );
  return [...new Set(expected)];
}

/** An event inside one turn, delegated or not. */
function applyToTurn(t: Transcript, turn: Turn, event: Event) {
  // Any other event ends the wait (the compaction itself ends with "compacted").
  turn.compacting = event.type === "compacting";
  switch (event.type) {
    case "compacting":
      break;
    case "message_start":
      turn.id = event.id;
      turn.bot = event.bot;
      break;
    case "delta":
      append(turn, "text", event.text);
      break;
    case "reasoning_delta":
      append(turn, "reasoning", event.text);
      break;
    case "tool_call_requested":
      // A reflection may have shown it through its permission request.
      if (findTool(turn, event.call.id)) break;
      turn.blocks.push({
        kind: "tool",
        callId: event.call.id,
        name: event.call.name,
        args: event.call.arguments,
      });
      break;
    case "judged":
    case "permission_asked": {
      let tool = findTool(turn, event.call_id);
      if (!tool) {
        // Calls made by the reflection have no request of their own.
        const name = event.type === "permission_asked" ? event.summary.split(" ")[0] : "";
        turn.blocks.push({ kind: "tool", callId: event.call_id, name, args: null });
        tool = turn.blocks.at(-1) as ToolBlock;
      }
      if (event.type === "judged") {
        tool.judged = { allowed: event.allowed, reason: event.reason };
      } else if (!tool.result) {
        tool.permission ??= {
          summary: event.summary,
          reason: event.reason,
          expiresAt: event.expires_at,
          waiting: true,
        };
      }
      break;
    }
    case "tool_result": {
      const tool = findTool(turn, event.call_id);
      if (!tool) break;
      tool.result = { content: event.content, isError: event.is_error };
      if (tool.permission) tool.permission.waiting = false;
      break;
    }
    case "ask_sent": {
      const tool = findTool(turn, event.call_id);
      if (tool) tool.background ??= { ticket: event.ticket };
      break;
    }
    case "ask_answered": {
      // Only sent between two steps: what the bot writes next is another text.
      turn.cut = true;
      const tool = findTool(turn, event.call_id);
      if (!tool) break;
      tool.background ??= { ticket: event.ticket };
      tool.background.answer = { content: event.content, isError: event.is_error };
      // A bot stopped midway never says it is done.
      if (tool.delegated?.status === "running") {
        end(tool.delegated, event.is_error ? "cancelled" : "done");
      }
      break;
    }
    case "delegated": {
      // By its id; without one, the call being served is the one still without result.
      const id = event.call_id;
      const tool = id
        ? findTool(turn, id)
        : turn.blocks.findLast((b): b is ToolBlock => b.kind === "tool" && !b.result);
      let child: Turn | undefined;
      if (tool) {
        if (!tool.delegated) tool.delegated = calledTurn(t, event.bot, tool);
        child = tool.delegated;
      } else {
        const found = () =>
          turn.blocks.findLast(
            (b) => b.kind === "delegated" && b.turn.bot === event.bot && b.turn.status === "running",
          );
        if (!found()) turn.blocks.push({ kind: "delegated", turn: newTurn(t, event.bot) });
        child = (found() as { turn: Turn }).turn;
      }
      child.startedAt ??= (id && t.started?.[id]) || Date.now();
      applyToTurn(t, child, event.event);
      break;
    }
    // Of a consulted bot: those of the bot of the conversation go through `apply`.
    case "files_changed": {
      const tool = findTool(turn, event.call_id);
      if (tool) record(tool, event);
      break;
    }
    case "learned":
      turn.blocks.push({
        kind: "learned",
        summary: event.summary,
        tool: event.tool || undefined,
        subject: event.tool ? event.subject : undefined,
        result: event.tool ? event.result : undefined,
      });
      break;
    case "warning":
      turn.blocks.push({ kind: "warning", message: event.message });
      break;
    case "compacted":
      turn.blocks.push({ kind: "compacted", messages: event.messages });
      break;
    case "message_end":
      turn.usage = event.usage;
      turn.stopReason = event.stop_reason ?? undefined;
      turn.costUsd = event.cost_usd ?? undefined;
      turn.costPartial = event.cost_partial;
      end(turn, "done");
      break;
    case "passed":
      end(turn, "done");
      break;
    case "cancelled":
      end(turn, "cancelled");
      break;
    case "error":
      turn.blocks.push({ kind: "error", message: event.message });
      end(turn, "error");
      break;
  }
}

const running = (t: Transcript) =>
  t.items.findLast((i): i is Turn => i.kind === "turn" && i.status === "running");

/** The running turn read `count` messages: what follows goes below them. */
function absorb(t: Transcript, id: number, count: number) {
  const turn = running(t);
  // Announced before its turn starts, for messages merged into it.
  if (!turn || turn.id !== id) return;
  const from = t.items.indexOf(turn) + 1;
  let to = from;
  while (to - from < count && t.items[to]?.kind === "user") to++;
  if (to === from) return;
  turn.status = "done";
  turn.split = true;
  settle(turn, turn.status, true);
  t.items.splice(to, 0, { ...newTurn(t, turn.bot, id), live: true });
}

/** Messages still waiting for their turn. */
const queued = (t: Transcript) => {
  const last = t.items.at(-1);
  return last?.kind === "user" && !!last.live;
};

/** The last reply, with its parts above the messages it read while working. */
export function lastReply(t: Transcript): Turn | undefined {
  const turns = t.items.filter((i): i is Turn => i.kind === "turn");
  const last = turns.pop();
  if (!last) return;
  let blocks = last.blocks;
  while (turns.at(-1)?.split) blocks = [...turns.pop()!.blocks, ...blocks];
  return { ...last, blocks };
}

const callOf = (event: Event) => ("call_id" in event ? event.call_id : undefined);

export function apply(t: Transcript, event: Event) {
  switch (event.type) {
    case "user_message": {
      const files = (event.attachments ?? []).map((a) => ({
        id: a.id,
        name: a.name,
        size: a.size,
        image: a.media_type.startsWith("image/"),
      }));
      const item = { ...userItem(t, event.text, files), live: true };
      if (event.call_id && event.replies?.length) {
        item.replied = { callId: event.call_id, replies: event.replies };
      }
      if (event.spoken) item.spoken = true;
      t.items.push(item);
      t.running = true;
      return;
    }
    // The state of the plan belongs to the conversation, not to a turn.
    case "plan":
    // The goal likewise: the conversation keeps it.
    case "goal":
      return;
    // The line that starts a turn of the goal; the loop keeps the conversation busy.
    case "nudged":
      t.items.push({ kind: "nudge", key: key(t), nudge: event.nudge });
      t.running = true;
      return;
    // The card is drawn from the call and its result; the questions are what
    // the server understood of the call.
    case "questions":
      (t.questions ??= {})[event.call_id] = event.questions;
      return;
    case "idle":
      t.running = false;
      return;
    case "files_changed": {
      const last = t.items.findLast((i): i is Turn => i.kind === "turn" && !!findTool(i, event.call_id));
      if (last) attach(t, last, event);
      return;
    }
    case "absorbed":
      absorb(t, event.id, event.count);
      return;
    case "warning":
    case "error": {
      const turn = running(t);
      if (turn) {
        applyToTurn(t, turn, event);
        if (turn.status !== "running") above(t, turn).forEach((part) => settle(part, turn.status));
      } else t.items.push({ kind: event.type, key: key(t), message: event.message });
      if (event.type === "error") t.running = queued(t);
      return;
    }
  }
  // A message still waiting keeps the conversation busy after this turn.
  const waiting = queued(t);
  let turn = t.items.findLast((i): i is Turn => i.kind === "turn" && i.id === event.id);
  if (turn && turn.status !== "running") turn = undefined;
  if (!turn) {
    // A result or an end for a turn that was never seen says nothing.
    if (event.type === "cancelled" || event.type === "passed") {
      t.running = false;
      return;
    }
    t.items.push({ ...newTurn(t, t.bot, event.id), live: true });
    turn = t.items.at(-1) as Turn;
  }
  const earlier = above(t, turn);
  // What concerns a call goes where the call is, maybe above a message read since.
  const callId = event.type === "tool_call_requested" ? event.call.id : callOf(event);
  const home = callId ? [turn, ...earlier].find((part) => findTool(part, callId)) : undefined;
  applyToTurn(t, home ?? turn, event);
  // Only a block that arrives live may celebrate.
  if (event.type === "learned") {
    const block = (home ?? turn).blocks.at(-1);
    if (block?.kind === "learned") block.live = true;
  }
  // The call may be above a message read since; the next step is written here.
  if (event.type === "ask_answered") turn.cut = true;
  if (turn.status !== "running") earlier.forEach((part) => settle(part, turn.status));
  if (event.type === "passed" && turn.blocks.length === 0) {
    t.items.splice(t.items.indexOf(turn), 1);
    // The part above is the last one now.
    if (earlier.length) earlier[0].split = false;
  }
  t.running =
    waiting ||
    (!["message_end", "cancelled", "passed"].includes(event.type) && turn.status !== "error");
}

/**
 * What a bot said last once the turn that called it was over was told by no
 * event: its exchange ends with its answer all the same.
 */
function conclude(block: ToolBlock) {
  const answer = block.background?.answer;
  const turn = block.delegated;
  if (!answer?.content || answer.isError || !turn) return;
  const said = turn.blocks.some((b) => b.kind === "text" && b.text.trim() === answer.content.trim());
  if (!said) turn.blocks.push({ kind: "text", text: answer.content });
}

/**
 * What the registry says of the background calls whose turn is over: no event
 * tells it before the next turn.
 */
export function follow(t: Transcript, tasks: TaskInfo[]) {
  const known = new Map(tasks.filter((k) => k.kind !== "cron").map((k) => [k.id, k]));
  if (!known.size) return;
  const now = running(t);
  for (const item of t.items) {
    if (item.kind !== "turn" || item.status === "running") continue;
    // A part of the turn under way: its events tell it.
    if (item.split && item.id === now?.id) continue;
    for (const block of item.blocks) {
      if (block.kind !== "tool" || !block.background || block.background.answer) continue;
      const task = known.get(block.background.ticket);
      if (!task) continue;
      if (task.state === "running") {
        block.background.over = false;
        // It had said nothing yet when the turn ended: no trace of it.
        if (!block.delegated && consults(block)) {
          block.delegated = { ...calledTurn(t, consulted(item, block), block), startedAt: task.created };
        }
        if (block.delegated) {
          block.delegated.status = "running";
          block.delegated.endedAt = undefined;
        }
        continue;
      }
      if (task.state === "done") {
        block.background.answer = { content: task.result ?? "", isError: !!task.is_error };
        // Makes the exchange of a call without a trace, else completes it.
        fabricate(t, item);
      }
      block.background.over = true;
      if (block.delegated?.status === "running") {
        end(block.delegated, task.state === "done" && !task.is_error ? "done" : "cancelled");
        block.delegated.endedAt = task.ended ?? block.delegated.endedAt;
      }
    }
  }
}

export interface PendingPermission extends Permission {
  callId: string;
  /** The bot that asks: maybe a consulted one. */
  bot: string;
  name: string;
  args: JsonValue;
}

/** Requests still waiting, consulted bots included. */
export function pendingPermissions(t: Transcript): PendingPermission[] {
  const found: PendingPermission[] = [];
  const visit = (turn: Turn) => {
    for (const block of turn.blocks) {
      if (block.kind === "delegated") visit(block.turn);
      if (block.kind !== "tool") continue;
      if (block.permission?.waiting) {
        const { callId, name, args } = block;
        found.push({ ...block.permission, callId, name, args, bot: turn.bot });
      }
      if (block.delegated) visit(block.delegated);
    }
  };
  for (const item of t.items) if (item.kind === "turn") visit(item);
  return found;
}

/** After a successful or refused answer. */
export function answered(t: Transcript, callId: string) {
  const visit = (turn: Turn) => {
    for (const block of turn.blocks) {
      if (block.kind === "delegated") visit(block.turn);
      if (block.kind !== "tool") continue;
      if (block.callId === callId && block.permission) block.permission.waiting = false;
      if (block.delegated) visit(block.delegated);
    }
  };
  for (const item of t.items) if (item.kind === "turn") visit(item);
}
