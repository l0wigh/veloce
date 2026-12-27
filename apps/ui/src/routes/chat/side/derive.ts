// What the side view shows, read from the transcript. Two speeds: the lists are light and
// never read the text a reply streams in; the diffs and the contents are computed for
// what is on screen only, once per call (the arguments and the result of a call do not change).
import type { FileChange } from "../../../lib/proto/FileChange";
import type { JsonValue } from "../../../lib/proto/serde_json/JsonValue";
import { threadOf, type Item, type ToolBlock, type Turn } from "../../../lib/stores/transcript";
import type { DiffLine } from "../../permissions/diff";
import { parts } from "../../permissions/input";
import { asks, delegatedTurns } from "../calls";
import { planOf } from "../plans";
import { artifacts, type Artifact } from "../shown";
import { baseName } from "../toolkit";
import { status, type ToolStatus } from "../tools";

/** A tool call and the turn that made it. */
interface Made {
  block: ToolBlock;
  turn: Turn;
  /** Unique in the thread, unlike the id of a call. */
  key: string;
}

/** Every tool call in the order of the thread, those of the consulted bots after the call to them. */
function made(items: Item[]): Made[] {
  const out: Made[] = [];
  const visit = (turn: Turn) =>
    turn.blocks.forEach((block, i) => {
      if (block.kind === "delegated") visit(block.turn);
      if (block.kind !== "tool") return;
      out.push({ block, turn, key: `${turn.key}:${i}` });
      if (block.delegated) visit(block.delegated);
    });
  for (const item of items) if (item.kind === "turn") visit(item);
  return out;
}

const worked = (block: ToolBlock) => block.result?.isError === false;

function field(args: JsonValue, name: string): JsonValue | undefined {
  return args && typeof args === "object" && !Array.isArray(args) ? args[name] : undefined;
}
function text(args: JsonValue, name: string): string {
  const value = field(args, name);
  return typeof value === "string" ? value : "";
}
const number = (args: JsonValue, name: string) => {
  const value = field(args, name);
  return typeof value === "number" ? value : undefined;
};

/** `./a//b` and `a/b` are one file. The folder of a call is not known: an absolute path stays apart. */
export function samePath(path: string): string {
  return path.replace(/\/{2,}/g, "/").replace(/\/(\.\/)+/g, "/").replace(/^(\.\/)+/, "") || path;
}

// ---- Code ----

export type Change = { key: string; callId: string; bot: string; args: JsonValue } & (
  | /** Read from the arguments: a history kept before the server told what changed. */
    { kind: "write" | "edit" }
  /** What the server saw on disk. `tool` and `target`: the call it changed during. */
  | { kind: "server"; file: FileChange; tool: string; shared: boolean }
);
export interface ChangedFile {
  path: string;
  changes: Change[];
}

/**
 * The files changed, in the order they were first touched. What the server saw
 * of a call is what counts; without it, the arguments of a `write` or `edit`
 * that did not fail.
 */
export function changedFiles(items: Item[]): ChangedFile[] {
  const files = new Map<string, ChangedFile>();
  const add = (path: string, change: Change) => {
    let file = files.get(path);
    if (!file) files.set(path, (file = { path, changes: [] }));
    file.changes.push(change);
  };
  for (const { block, turn, key } of made(items)) {
    const from = { key, callId: block.callId, bot: turn.bot, args: block.args };
    if (block.changed) {
      for (const file of block.changed.files) {
        add(file.path, { ...from, kind: "server", file, tool: block.name, shared: block.changed.shared });
      }
      continue;
    }
    const kind = baseName(block.name);
    if ((kind !== "write" && kind !== "edit") || !worked(block)) continue;
    const path = samePath(text(block.args, "path"));
    if (path) add(path, { ...from, kind });
  }
  return [...files.values()];
}

/** How many changed files the server saw and did not list. */
export function unlisted(items: Item[]): number {
  return made(items).reduce((n, { block }) => n + (block.changed?.more ?? 0), 0);
}

/** `undefined` when only the arguments are known. */
export function fileState({ changes }: ChangedFile): FileChange["kind"] | undefined {
  const seen = changes.flatMap((c) => (c.kind === "server" ? [c.file.kind] : []));
  if (!seen.length) return undefined;
  if (seen.at(-1) === "deleted") return "deleted";
  return changes[0]!.kind === "server" && seen[0] === "created" ? "created" : "modified";
}

export interface Hunk {
  header: string;
  lines: DiffLine[];
}
const cuts = new WeakMap<object, Hunk[]>();

/** The unified diff of the server, hunk by hunk. */
export function hunksOf(file: FileChange): Hunk[] {
  let out = cuts.get(file);
  if (out) return out;
  cuts.set(file, (out = []));
  for (const line of (file.diff ?? "").replace(/\n$/, "").split("\n")) {
    if (line.startsWith("@@")) out.push({ header: line, lines: [] });
    else out.at(-1)?.lines.push({ sign: line[0] as DiffLine["sign"], text: line.slice(1) });
  }
  return out;
}

export interface Diff {
  lines: DiffLine[];
  added: number;
  removed: number;
}
const diffs = new WeakMap<object, Diff>();

/** What one call changed, with the same count of lines as in the thread. */
export function diffOf(change: Change): Diff {
  if (change.kind === "server") {
    const { added, removed } = change.file;
    return { lines: hunksOf(change.file).flatMap((h) => h.lines), added, removed };
  }
  const cached = diffs.get(change.args as object);
  if (cached) return cached;
  const part = parts(change.kind, change.args).find((p) => p.kind === "diff");
  const lines = part?.kind === "diff" ? part.lines : [];
  const count = (sign: DiffLine["sign"]) => lines.filter((l) => l.sign === sign).length;
  const diff = { lines, added: count("+"), removed: count("-") };
  diffs.set(change.args as object, diff);
  return diff;
}

export function totals(file: ChangedFile): { added: number; removed: number } {
  let [added, removed] = [0, 0];
  for (const change of file.changes) {
    const diff = diffOf(change);
    added += diff.added;
    removed += diff.removed;
  }
  return { added, removed };
}

/** `write` or `edit`, when the call was one: its arguments say the text it gave. */
function given(change: Change): "write" | "edit" | null {
  if (change.kind !== "server") return change.kind;
  const tool = baseName(change.tool);
  return tool === "write" || tool === "edit" ? tool : null;
}

const newSide = (lines: DiffLine[]) => lines.filter((l) => l.sign !== "-").map((l) => l.text);

/** The file after `change`, from what it held before; `null` if not known. */
function after(content: string | null, change: Change): string | null {
  if (change.kind === "server") {
    const { file } = change;
    // Neither copied nor shown, whatever the arguments hold.
    if (file.why_no_diff === "sensitive" || file.kind === "deleted") return null;
  }
  const tool = given(change);
  if (tool === "write") return text(change.args, "content");
  if (tool === "edit") {
    const old = text(change.args, "old");
    const found = content?.split(old);
    // The tool replaces a single occurrence: anything else means the file changed in between.
    return old && found?.length === 2 ? found.join(text(change.args, "new")) : null;
  }
  if (change.kind !== "server" || change.file.kind !== "created" || change.file.why_no_diff) return null;
  const lines = newSide(diffOf(change).lines);
  return lines.length ? `${lines.join("\n")}\n` : "";
}

function piece(change: Change): string {
  if (change.kind === "server" && (change.file.why_no_diff === "sensitive" || !given(change))) {
    return newSide(diffOf(change).lines).join("\n");
  }
  return text(change.args, given(change) === "write" ? "content" : "new");
}

/**
 * What the conversation knows of a file: the whole of it if it was written in
 * one go and every later change is known, else only the new text of each change.
 */
export function contentOf(file: ChangedFile): { whole: true; text: string } | { whole: false; pieces: string[] } {
  const content = file.changes.reduce(after, null);
  if (content !== null) return { whole: true, text: content };
  return { whole: false, pieces: file.changes.map(piece).filter(Boolean) };
}

// ---- Artifacts ----

export interface Page {
  name: string;
  /** From the oldest. */
  versions: (Artifact & { callId: string })[];
}

/** The pages shown, by name. The thread numbers the versions of its own; those of consulted bots follow. */
export function pages(items: Item[]): Page[] {
  const out = new Map<string, Page>();
  for (const [callId, artifact] of artifacts([...items, ...delegatedTurns(items)])) {
    let page = out.get(artifact.name);
    if (!page) out.set(artifact.name, (page = { name: artifact.name, versions: [] }));
    page.versions.push({ ...artifact, callId });
  }
  return [...out.values()];
}

// ---- Plan ----

/** The call that presented the last plan. */
export function lastPlan(items: Item[]): string | null {
  for (const item of items.toReversed()) {
    if (item.kind !== "turn") continue;
    const found = item.blocks.findLast((b) => b.kind === "tool" && planOf(b) !== null);
    if (found?.kind === "tool") return found.callId;
  }
  return null;
}

// ---- Sources ----

const SOURCES = {
  read: { kind: "file", arg: "path" },
  doc_read: { kind: "doc", arg: "name" },
  http_fetch: { kind: "page", arg: "url" },
  web_search: { kind: "search", arg: "query" },
  grep: { kind: "grep", arg: "pattern" },
} as const;

export interface Source {
  key: string;
  kind: (typeof SOURCES)[keyof typeof SOURCES]["kind"];
  /** The path, the address or the words searched for. Untrusted text. */
  target: string;
  /** Every call that consulted it, from the oldest. */
  calls: ToolBlock[];
}

/** What the bots consulted, each once, in the order of the thread. */
export function sources(items: Item[]): Source[] {
  const out = new Map<string, Source>();
  for (const { block } of made(items)) {
    const name = baseName(block.name);
    if (!Object.hasOwn(SOURCES, name) || !worked(block)) continue;
    const { kind, arg } = SOURCES[name as keyof typeof SOURCES];
    const raw = text(block.args, arg).trim();
    // `doc_read` without a name lists the documents.
    if (!raw) continue;
    const target = kind === "file" ? samePath(raw) : raw;
    // The part after `#` is the same page; the same words in another folder are another search.
    const same = kind === "page" ? raw.replace(/#.*$/s, "") : kind === "grep" ? `${raw}\n${text(block.args, "path")}` : target;
    const key = `${kind}:${same}`;
    const known = out.get(key);
    if (known) known.calls.push(block);
    else out.set(key, { key, kind, target, calls: [block] });
  }
  return [...out.values()];
}

export interface Seen {
  /** What the bot received, without the header of a web page. */
  text: string;
  /** Title of a web page. */
  title?: string;
  /** Bytes the server took out of the middle. */
  cut?: number;
  /** Only a part of the page was asked for or fitted. */
  part?: { shown: number; total: number };
  /** The server removed the old result from the history. */
  gone?: boolean;
}

// Written by the server: veloce-tools (lib.rs, web/mod.rs) and veloce-core (context.rs).
const CUT = /\n\[… (\d+) bytes cut …\]\n/;
const PART = /\n\[truncated: (\d+) characters of (\d+) shown from \d+; call again with offset=\d+\]\s*$/;
const GONE = /^\[tool_result (?:#\d+|removed to save room), ~\d+ tokens — .*\]$/;
const [BEGIN, END] = ["<<<web content\n", "\nweb content>>>"];

const results = new WeakMap<object, Seen>();

/** The result of a consultation, and what is missing from it. */
export function seen(block: ToolBlock): Seen {
  const result = block.result;
  if (!result) return { text: "" };
  let found = results.get(result);
  if (!found) results.set(result, (found = readResult(baseName(block.name), result.content)));
  return found;
}

function readResult(name: string, content: string): Seen {
  if (GONE.test(content.trim())) return { text: "", gone: true };
  const cut = CUT.exec(content);
  const out: Seen = { text: content };
  if (cut) out.cut = Number(cut[1]);
  if (name !== "http_fetch") return out;
  const part = PART.exec(content);
  if (part) out.part = { shown: Number(part[1]), total: Number(part[2]) };
  const [begin, end] = [content.indexOf(BEGIN), content.lastIndexOf(END)];
  if (begin < 0) return out;
  out.title = /^title: (.+)$/m.exec(content.slice(0, begin))?.[1];
  out.text = content.slice(begin + BEGIN.length, end > begin ? end : undefined);
  return out;
}

/** The lines a `read` or `doc_read` gave; `null` for the file from its start, without a limit. */
export function linesOf(block: ToolBlock): { from: number; to?: number } | null {
  const offset = number(block.args, "offset");
  const limit = number(block.args, "limit");
  if (limit === undefined && (offset ?? 1) <= 1) return null;
  const from = Math.max(1, offset ?? 1);
  const { text, cut, gone } = seen(block);
  // What was cut out cannot be counted.
  if (cut || gone || !text) return { from };
  return { from, to: from + text.replace(/\n$/, "").split("\n").length - 1 };
}

/** The start of a text, for a list. */
export function excerpt(text: string, max = 280): string {
  const start = text.slice(0, max * 4).replace(/\n\s*\n/g, "\n").trim();
  return start.length > max || text.length > max * 4 ? `${start.slice(0, max).trimEnd()}…` : start;
}

/** The address, if it can be a link. */
export function webLink(url: string): string | null {
  try {
    const { protocol, href } = new URL(url);
    return protocol === "https:" || protocol === "http:" ? href : null;
  } catch {
    return null;
  }
}

// ---- Calls ----

export interface BotCall {
  key: string;
  /** Absent for a consulted bot whose call is not on screen. */
  block?: ToolBlock;
  /** What the bot did; absent for a note, or a call that never reached it. */
  turn?: Turn;
  bot: string;
  /** The named conversation it was called in. */
  thread?: string;
  from: string;
  /** The turn that called still runs. */
  calling: boolean;
  request: string;
}

const REQUEST: Record<string, string> = { ask: "question", subagent: "task", send: "message" };

/** The calls to other bots, subagents and notes, in the order of the thread. */
export function botCalls(items: Item[]): BotCall[] {
  const out: BotCall[] = [];
  const visit = (turn: Turn) => {
    const from = turn.bot;
    const calling = turn.status === "running";
    turn.blocks.forEach((block, i) => {
      const key = `${turn.key}:${i}`;
      if (block.kind === "delegated") {
        out.push({ key, turn: block.turn, bot: block.turn.bot, from, calling, request: "" });
        visit(block.turn);
      } else if (block.kind === "tool") {
        const name = baseName(block.name);
        const child = block.delegated;
        if (!child && !Object.hasOwn(REQUEST, name)) return;
        const bot = child?.bot || text(block.args, name === "send" ? "to" : "bot") || from;
        const request = Object.hasOwn(REQUEST, name) ? text(block.args, REQUEST[name]) : "";
        const thread = name === "ask" ? threadOf(block.args) : undefined;
        out.push({ key, block, turn: child, bot, thread, from, calling, request });
        if (child) visit(child);
      }
    });
  };
  for (const item of items) if (item.kind === "turn") visit(item);
  return out;
}

export function callStatus({ block, turn, calling }: BotCall): ToolStatus {
  if (block?.permission?.waiting || (turn && asks(turn))) return "waiting";
  const own = block && status(block, calling);
  if (own === "background" || turn?.status === "running") return "running";
  if (own && own !== "done") return own;
  if (turn?.status === "error") return "failed";
  if (turn?.status === "cancelled") return "stopped";
  return "done";
}

/** The call whose request waits for the human: the call itself, or one the bot made. */
export function waitingId({ block, turn }: BotCall): string | null {
  if (block?.permission?.waiting) return block.callId;
  const inner = turn?.blocks.find((b) => b.kind === "tool" && b.permission?.waiting);
  return inner?.kind === "tool" ? inner.callId : null;
}

/** What the bot said last; for a call that never reached it, why. */
export function answerOf({ block, turn }: BotCall): string {
  const said = turn?.blocks.findLast((b) => b.kind === "text" && b.text.trim() !== "");
  if (said?.kind === "text") return said.text.trim();
  return !turn && block?.result?.isError ? block.result.content.trim() : "";
}

// ---- The button ----

/** How many things the side view holds: the number on its button. */
export function sideCount(items: Item[]): number {
  return changedFiles(items).length + pages(items).length + (lastPlan(items) ? 1 : 0);
}
