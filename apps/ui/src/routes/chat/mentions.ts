// The logic of `@` and `/` in the message field, apart from the screen. Choosing
// from the list only inserts text: nothing else is sent.

export interface Trigger {
  kind: "at" | "slash";
  /** Where the sign is in the text. */
  start: number;
  /** What was typed after the sign, up to the caret. */
  query: string;
}

export interface Entry {
  kind: "bot" | "file" | "skill";
  /** What is inserted, sign included. */
  insert: string;
  label: string;
  detail?: string;
  /** A folder: choosing it goes down into it, the list stays open. */
  dir?: boolean;
}

/**
 * The sign being typed at the caret. `@` counts at the start or after a space;
 * `/` only as the very first character, so that a path in the middle opens nothing.
 */
export function trigger(text: string, caret: number): Trigger | null {
  const before = text.slice(0, caret);
  const space = Math.max(before.lastIndexOf(" "), before.lastIndexOf("\n"), before.lastIndexOf("\t"));
  const start = space + 1;
  const sign = before[start];
  if (sign === "@") return { kind: "at", start, query: before.slice(start + 1) };
  if (sign === "/" && start === 0) return { kind: "slash", start, query: before.slice(1) };
  return null;
}

const plain = (s: string) => s.toLowerCase();

/** Names that start with the query first, then the ones that hold it. */
function rank<T>(items: T[], query: string, name: (item: T) => string): T[] {
  const q = plain(query);
  if (!q) return items;
  const starts: T[] = [];
  const holds: T[] = [];
  for (const item of items) {
    const n = plain(name(item));
    if (n.startsWith(q)) starts.push(item);
    else if (n.includes(q)) holds.push(item);
  }
  return [...starts, ...holds];
}

/** The bots, without the conversation's own. */
export function botEntries(names: string[], current: string, query: string): Entry[] {
  return rank(
    names.filter((n) => n !== current),
    query,
    (n) => n,
  ).map((n) => ({ kind: "bot", insert: `@${n}`, label: n }));
}

export function fileEntries(found: { path: string; dir: boolean }[]): Entry[] {
  return found.map((f) => ({
    kind: "file",
    insert: `@${f.path}`,
    label: f.path,
    dir: f.dir,
  }));
}

export function skillEntries(
  skills: { name: string; description: string }[],
  query: string,
): Entry[] {
  return rank(skills, query, (s) => s.name).map((s) => ({
    kind: "skill",
    insert: `/${s.name}`,
    label: s.name,
    detail: s.description,
  }));
}

/** The modes of a conversation that the message field switches with a command of the same name. */
export const MODES = ["plan", "copilot"] as const;
export type Mode = (typeof MODES)[number];

/**
 * `/plan` and `/copilot` first, drawn as skills: they are commands of the
 * message field, not skills of the bot, so a skill of that name is not listed
 * twice.
 */
export function commandEntries(query: string, commands: { name: Mode; detail: string }[]): Entry[] {
  const q = plain(query);
  return commands
    .filter((c) => c.name.startsWith(q))
    .map((c) => ({ kind: "skill", insert: `/${c.name}`, label: c.name, detail: c.detail }));
}

/** `/goal`, likewise: the command of the message field, which opens the start window. */
export function goalEntries(query: string, detail: string): Entry[] {
  const q = plain(query);
  return "goal".startsWith(q) ? [{ kind: "skill", insert: "/goal", label: "goal", detail }] : [];
}

/**
 * A mode command and what follows, if the message starts with one of `modes`:
 * the mode is turned on, then the rest (maybe nothing) is what is sent.
 */
export function modeCommand(text: string, modes: readonly Mode[]): { mode: Mode; rest: string } | null {
  const found = /^\/([a-z]+)(?:\s+([\s\S]*))?$/.exec(text.trim());
  const mode = found && modes.find((m) => m === found[1]);
  return mode ? { mode, rest: (found[2] ?? "").trim() } : null;
}

export type Move = { to: number } | "pick" | "close";

/**
 * What a key does to the open list; `null` if it is not the list's (then Enter
 * sends as usual). With the list open, Enter and Tab choose: they never send.
 */
export function listKey(
  e: Pick<KeyboardEvent, "key" | "shiftKey" | "isComposing" | "keyCode">,
  count: number,
  current: number,
): Move | null {
  if (count === 0 || e.isComposing || e.keyCode === 229) return null;
  if (e.key === "ArrowDown") return { to: Math.min(count - 1, current + 1) };
  if (e.key === "ArrowUp") return { to: Math.max(0, current - 1) };
  if ((e.key === "Enter" || e.key === "Tab") && !e.shiftKey) return "pick";
  if (e.key === "Escape") return "close";
  return null;
}

/** The text with the typed token replaced by the choice, and where the caret goes. */
export function insert(
  text: string,
  caret: number,
  at: Trigger,
  entry: Entry,
): { text: string; caret: number } {
  // A folder is not finished: no space, so that the list goes on below it.
  const rest = text.slice(caret);
  const head = text.slice(0, at.start) + entry.insert;
  if (entry.dir) return { text: head + rest, caret: head.length };
  // A space is already there: step over it instead of doubling it.
  const space = rest.startsWith(" ") ? "" : " ";
  return { text: head + space + rest, caret: head.length + 1 };
}

/**
 * Asks at most once every `gap` ms, the last question wins, and an answer that
 * is no longer wanted is dropped. (A call cannot be taken back; its answer can
 * be ignored.)
 */
export class Latest<T> {
  private timer: ReturnType<typeof setTimeout> | undefined;
  private want: string | undefined;
  private last = -Infinity;
  private seq = 0;

  constructor(
    private readonly call: (query: string) => Promise<T>,
    private readonly done: (answer: T) => void,
    private readonly gap = 150,
    private readonly now: () => number = () => Date.now(),
  ) {}

  ask(query: string) {
    this.want = query;
    // Anything under way is out of date.
    this.seq++;
    if (this.timer !== undefined) return;
    const wait = Math.max(0, this.last + this.gap - this.now());
    this.timer = setTimeout(() => this.run(), wait);
  }

  cancel() {
    this.seq++;
    this.want = undefined;
    clearTimeout(this.timer);
    this.timer = undefined;
  }

  private run() {
    this.timer = undefined;
    const query = this.want;
    if (query === undefined) return;
    this.last = this.now();
    const mine = this.seq;
    this.call(query).then(
      (answer) => {
        if (mine === this.seq) this.done(answer);
      },
      () => {},
    );
  }
}
