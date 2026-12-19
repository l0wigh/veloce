// `ask_user` in the thread: where each series stands (read from the history and
// the live events, as the server reads it), the form that answers it, and what
// is sent. The server decides; this checks the same things before sending, and
// is never more permissive: what it accepts the server accepts.
import type { Question } from "../../lib/proto/Question";
import type { Reply } from "../../lib/proto/Reply";
import type { Block, Item, Replied } from "../../lib/stores/transcript";

export const ASK = "ask_user";
/** Longest reply, in characters (crates/veloce-core/src/questions.rs). */
export const MAX_REPLY = 20_000;

/** Waiting for the human, answered, or left aside by a message written instead. */
export type Standing = "pending" | "answered" | "unanswered";

export interface Series {
  callId: string;
  questions: Question[];
  standing: Standing;
  /** What the human answered. */
  replies?: Reply[];
}

/**
 * The series of the thread, by call id: a call of `ask_user` that worked, whose
 * questions the server gave. Its state is the one the server derives: the next
 * message of the human holds its replies (answered) or does not (unanswered);
 * no message came yet (pending).
 */
export function series(t: {
  items: Item[];
  questions?: Record<string, Question[]>;
}): Map<string, Series> {
  const out = new Map<string, Series>();
  t.items.forEach((item, at) => {
    if (item.kind !== "turn") return;
    for (const block of item.blocks as Block[]) {
      if (block.kind !== "tool" || block.name !== ASK) continue;
      const questions = t.questions?.[block.callId];
      if (!questions || !block.result || block.result.isError) continue;
      const next = t.items.slice(at + 1).find((i) => i.kind === "user");
      const replied: Replied | undefined = next?.kind === "user" ? next.replied : undefined;
      const mine = replied?.callId === block.callId;
      out.set(block.callId, {
        callId: block.callId,
        questions,
        standing: !next ? "pending" : mine ? "answered" : "unanswered",
        replies: mine ? replied.replies : undefined,
      });
    }
  });
  return out;
}

/** The call of a series is not shown as a tool call: not while it runs, not once it is a card. */
export const isAsk = (block: Block) => block.kind === "tool" && block.name === ASK;

// ---- The form ----

export interface Field {
  /** "Decide for me", or skipped: the rest of the field is then ignored. */
  mode: "" | "decide" | "skip";
  /** Labels of the options chosen. */
  picked: string[];
  /** The free answer is chosen. */
  other: boolean;
  otherText: string;
  /** What is typed, for `text` and `number`. */
  text: string;
  /** For `confirm`. */
  yes: boolean | null;
}

export type Form = Field[];

export function blank(q: Question): Field {
  return {
    mode: "",
    picked: [],
    other: false,
    otherText: "",
    text: q.default === undefined ? "" : String(q.default),
    yes: null,
  };
}

/** What is typed in a card, by conversation and call: it survives a redraw of the thread and a lost connection. */
export const drafts = new Map<string, { form: Form; step: number }>();

export const blankForm = (qs: Question[]): Form => qs.map(blank);

/** What a key of the card chooses. */
export type Choice = { option: string } | { other: true } | { yes: boolean };

/** The nth choice (from 1) as the card lists it: the options, then the free answer. */
export function choiceAt(q: Question, n: number): Choice | null {
  if (q.kind === "confirm") return n === 1 ? { yes: true } : n === 2 ? { yes: false } : null;
  if (q.kind !== "single" && q.kind !== "multi") return null;
  const options = q.options ?? [];
  if (n >= 1 && n <= options.length) return { option: options[n - 1].label };
  return q.other && n === options.length + 1 ? { other: true } : null;
}

/** The field once a choice is made: a single choice replaces, a multiple one toggles. */
export function pick(q: Question, field: Field, choice: Choice): Field {
  const f: Field = { ...field, picked: [...field.picked], mode: "" };
  if ("yes" in choice) return { ...f, yes: choice.yes };
  const multi = q.kind === "multi";
  if ("other" in choice) {
    f.other = multi ? !f.other : true;
    if (!multi) f.picked = [];
    return f;
  }
  const had = f.picked.includes(choice.option);
  if (multi) f.picked = had ? f.picked.filter((l) => l !== choice.option) : [...f.picked, choice.option];
  else {
    f.picked = [choice.option];
    f.other = false;
  }
  return f;
}

export function isPicked(field: Field, choice: Choice): boolean {
  if ("yes" in choice) return field.yes === choice.yes;
  if ("other" in choice) return field.other;
  return field.picked.includes(choice.option);
}

/** A number as a person writes it: a comma is a point. */
export function parseNumber(raw: string): number | null {
  const text = raw.trim().replace(",", ".");
  if (!/^[+-]?(\d+(\.\d*)?|\.\d+)$/.test(text)) return null;
  const value = Number(text);
  return Number.isFinite(value) ? value : null;
}

/** Why an answer cannot be sent, when the person should be told. */
export type Problem =
  | { code: "many"; n: number; max: number }
  | { code: "nan" }
  | { code: "range"; min?: number; max?: number }
  | { code: "long"; max: number };

export interface Check {
  ok: boolean;
  /** Absent when the answer is only not given yet. */
  problem?: Problem;
  /** Choices made, for a multiple question. */
  count?: number;
}

/** The choices made: the free answer counts for one once it says something. */
export function count(field: Field): number {
  return field.picked.length + (field.other && field.otherText.trim() ? 1 : 0);
}

/** Whether the question can go on, as the server would judge its reply. */
export function check(q: Question, f: Field): Check {
  if (f.mode === "decide") return { ok: true };
  if (f.mode === "skip") return { ok: !!q.optional };
  switch (q.kind) {
    case "single": {
      // The free answer chosen but empty is not an answer yet.
      const n = count(f);
      return { ok: n === 1 && !(f.other && !f.otherText.trim()) };
    }
    case "multi": {
      const n = count(f);
      const waiting = f.other && !f.otherText.trim();
      const max = q.max ?? Infinity;
      if (n > max) return { ok: false, problem: { code: "many", n, max }, count: n };
      return { ok: !waiting && n >= Math.max(q.min ?? 1, 1), count: n };
    }
    case "confirm":
      return { ok: f.yes !== null };
    case "text": {
      if (f.text.length > MAX_REPLY) return { ok: false, problem: { code: "long", max: MAX_REPLY } };
      return { ok: !!q.optional || f.text.trim() !== "" };
    }
    case "number": {
      if (!f.text.trim()) return { ok: false };
      const value = parseNumber(f.text);
      if (value === null) return { ok: false, problem: { code: "nan" } };
      const low = q.min !== undefined && value < q.min;
      const high = q.max !== undefined && value > q.max;
      if (low || high) return { ok: false, problem: { code: "range", min: q.min, max: q.max } };
      return { ok: true };
    }
  }
}

/** The reply to a question; call it only when `check` is `ok`. */
export function reply(q: Question, f: Field): Reply {
  if (f.mode === "decide") return { type: "delegated" };
  if (f.mode === "skip") return { type: "skipped" };
  switch (q.kind) {
    case "single":
    case "multi": {
      // In the order of the options, whatever the order of the clicks.
      const selected = (q.options ?? []).map((o) => o.label).filter((l) => f.picked.includes(l));
      const other = f.other ? f.otherText.trim() : "";
      return other ? { type: "choices", selected, other } : { type: "choices", selected };
    }
    case "confirm":
      return { type: "confirm", yes: f.yes === true };
    case "text":
      // An optional field left empty is a question passed.
      return !f.text.trim() && q.optional ? { type: "skipped" } : { type: "text", text: f.text };
    case "number":
      return { type: "number", value: parseNumber(f.text) ?? 0 };
  }
}

export const allOk = (qs: Question[], form: Form) => qs.every((q, i) => check(q, form[i]).ok);

/** The replies to send, one per question. */
export const replies = (qs: Question[], form: Form): Reply[] => qs.map((q, i) => reply(q, form[i]));

// ---- What was answered, in words ----

export type Word = "yes" | "no" | "delegated" | "skipped" | "empty";

export interface Said {
  /** `delegated` and `skipped` are drawn apart from a written answer. */
  kind: "text" | "delegated" | "skipped";
  text: string;
}

export function said(q: Question, r: Reply, word: (w: Word) => string): Said {
  switch (r.type) {
    case "delegated":
      return { kind: "delegated", text: word("delegated") };
    case "skipped":
      return { kind: "skipped", text: word("skipped") };
    case "confirm":
      return { kind: "text", text: word(r.yes ? "yes" : "no") };
    case "number":
      return { kind: "text", text: q.unit ? `${r.value} ${q.unit}` : String(r.value) };
    case "text":
      return { kind: "text", text: r.text.trim() || word("empty") };
    case "choices": {
      const all = [...r.selected, ...(r.other?.trim() ? [r.other.trim()] : [])];
      return { kind: "text", text: all.join(", ") || word("empty") };
    }
  }
}

/** The label of a question in a line: its header, else its title. */
export const labelOf = (q: Question) => q.header?.trim() || q.title;

// ---- The keyboard ----

const TYPED = new Set(["text", "search", "email", "url", "tel", "number", "password"]);

/** The focus is in a field where keys are letters: the keys of the card keep out. */
export function typing(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || !("tagName" in el)) return false;
  if (el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable) return true;
  return el.tagName === "INPUT" && TYPED.has((el as HTMLInputElement).type);
}
