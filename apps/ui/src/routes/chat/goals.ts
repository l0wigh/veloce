// Goal mode in the interface: the command, the limits of the start window and
// how they are read, and what the bar and the cards say. The server decides
// (crates/veloce-core/src/goal.rs); this checks the same bounds before sending.
import type { GoalReason } from "../../lib/proto/GoalReason";
import type { GoalState } from "../../lib/proto/GoalState";
import type { Nudge } from "../../lib/proto/Nudge";
import type { Item } from "../../lib/stores/transcript";
import { cost } from "./format";
import { prefs } from "../../lib/stores/prefs.svelte";

/** The bounds of the server. */
export const DEFAULT_TURNS = 20;
export const MIN_TURNS = 1;
export const MAX_TURNS = 200;
export const MIN_MINUTES = 5;
export const MAX_MINUTES = 24 * 60;
export const MAX_OBJECTIVE = 4000;
/** The tool of the bot that reports; its report is the card, not a tool call. */
export const GOAL_DONE = "goal_done";

/** The choices of each row of the window; `null` is "none". */
export const PRESETS = {
  turns: [10, 20, 50, 100],
  cap: [5, 10, 20],
  minutes: [30, 60, 120, 240],
} as const;

/** `/goal` and what follows it, if the message starts with the command. */
export function goalCommand(text: string): { rest: string } | null {
  const found = /^\/goal(?:\s+([\s\S]*))?$/.exec(text.trim());
  return found ? { rest: (found[1] ?? "").trim() } : null;
}

export type Row = "turns" | "cap" | "minutes";
/** What the human typed in "Other…" is wrong for this reason, or `null`. */
export type Problem = "turns" | "cap_empty" | "cap_positive" | "minutes_empty" | "minutes_range";

/** A number as typed: a comma may stand for the point. `NaN` when it is not one. */
export function typed(raw: string): number {
  const text = raw.trim().replace(",", ".");
  return /^\d+(\.\d+)?$/.test(text) ? Number(text) : NaN;
}

export interface Limits {
  turns: number | null;
  cap: number | null;
  minutes: number | null;
  /** The value of a row is typed in "Other…". */
  other: Record<Row, boolean>;
  text: Record<Row, string>;
  /** The unit of the typed duration. */
  unit: "min" | "h";
}

export const defaults = (): Limits => ({
  turns: DEFAULT_TURNS,
  cap: null,
  minutes: null,
  other: { turns: false, cap: false, minutes: false },
  text: { turns: "", cap: "", minutes: "" },
  unit: "min",
});

/** The value of a row and what is wrong with it. */
export function read(limits: Limits, row: Row): { value: number | null; problem: Problem | null } {
  if (!limits.other[row]) return { value: limits[row], problem: null };
  const raw = limits.text[row].trim();
  const n = typed(raw);
  if (row === "turns") {
    return Number.isInteger(n) && n >= MIN_TURNS && n <= MAX_TURNS
      ? { value: n, problem: null }
      : { value: null, problem: "turns" };
  }
  if (row === "cap") {
    if (raw === "") return { value: null, problem: "cap_empty" };
    return n > 0 ? { value: n, problem: null } : { value: null, problem: "cap_positive" };
  }
  if (raw === "") return { value: null, problem: "minutes_empty" };
  const minutes = Math.round(limits.unit === "h" ? n * 60 : n);
  return minutes >= MIN_MINUTES && minutes <= MAX_MINUTES
    ? { value: minutes, problem: null }
    : { value: null, problem: "minutes_range" };
}

/** No goal is running or paused: a new one can start, and takes the place of a reported one. */
export function goalFree(goal: GoalState | undefined): boolean {
  return !goal || !["running", "paused"].includes(goal.phase);
}

/**
 * "Resume" on a stopped goal: the server gives more turns or time if they ran
 * out, but never goes over a spending cap.
 */
export const resumable = (goal: GoalState) => goal.phase === "stopped" && goal.reason !== "cap" && !capped(goal);

/** The spending cap is reached: the server refuses to start this goal again. */
export const capped = (goal: GoalState) =>
  goal.cap_microusd !== undefined && goal.spent_microusd >= goal.cap_microusd;

/**
 * The goal of a plan is confirmed on its own card, where it can also go on:
 * the report of the plan then has no key of its own. True while it runs too,
 * as the plan is reported a moment before the goal, at the end of the turn.
 */
export const confirmsPlan = (goal: GoalState | undefined) =>
  !!goal && !!goal.from_plan && ["running", "reported"].includes(goal.phase);

/** What `goal.start` is called with; `null` while a row is wrong. */
export function request(limits: Limits) {
  const [turns, cap, minutes] = (["turns", "cap", "minutes"] as const).map((r) => read(limits, r));
  if (turns.problem || cap.problem || minutes.problem) return null;
  return {
    max_turns: turns.value ?? DEFAULT_TURNS,
    ...(cap.value !== null ? { cap_usd: cap.value } : {}),
    ...(minutes.value !== null ? { max_minutes: minutes.value } : {}),
  };
}

/** A duration in minutes: `45 min`, `2 h`, `1 h 30`. */
export function minutesText(minutes: number): string {
  if (minutes < 60) return `${minutes} min`;
  const [h, m] = [Math.floor(minutes / 60), minutes % 60];
  return m ? `${h} h ${String(m).padStart(2, "0")}` : `${h} h`;
}

/** Working time so far: seconds under a minute, then minutes. */
export function elapsedText(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  return total < 60 ? `${total} s` : minutesText(Math.floor(total / 60));
}

/**
 * Working time of the goal at `now`. The server adds a turn's duration only
 * when the turn ends, so while the loop runs (`running`) the time since the
 * last state received (`since`) is added; paused, waiting or stopped, it
 * stays at `elapsed_ms`. All times in milliseconds, `now` and `since` on the
 * same clock.
 */
export function liveElapsed(elapsedMs: number, running: boolean, since: number, now: number): number {
  return elapsedMs + (running ? Math.max(0, now - since) : 0);
}

/** Millionths of a dollar as money. */
export const money = (micro: number) => cost(micro / 1_000_000);

/** A cap is set in whole or half dollars most of the time: no useless cents. */
export function capText(usd: number): string {
  const whole = Number.isInteger(usd);
  return new Intl.NumberFormat(prefs.locale, {
    style: "currency",
    currency: "USD",
    currencyDisplay: "narrowSymbol",
    minimumFractionDigits: whole ? 0 : 2,
    maximumFractionDigits: 2,
  }).format(usd);
}

/**
 * What the thin line of the thread says: turn, then spent and time if limits
 * were set; below it, what is missing according to the reviewer.
 */
export function nudgeParts(n: Nudge): {
  turn: { n: number; max: number };
  extra: string[];
  reason?: string;
} {
  const extra: string[] = [];
  if (n.cap_microusd !== undefined) {
    extra.push(`${money(n.spent_microusd ?? 0)} / ${capText(n.cap_microusd / 1_000_000)}`);
  }
  if (n.max_minutes !== undefined) {
    extra.push(`${minutesText(n.elapsed_minutes ?? 0)} / ${minutesText(n.max_minutes)}`);
  }
  return { turn: { n: n.turn, max: n.max_turns }, extra, reason: n.reason?.trim() || undefined };
}

/**
 * What the bar shows: the loop works, waits for an answer (`ask`) or for work
 * in the background (`work`), or is paused for a reason (`waiting`: the bot
 * cannot go on without the human or something outside; `plan`, `copilot`: the
 * human turned that mode on).
 */
export type Standing = "run" | "work" | "ask" | "waiting" | "subscription" | "plan" | "copilot" | "restart";

/**
 * Whether the loop waits for the human. `awaiting_answer` is read from the
 * database and stays true until the answer is written at the end of the turn
 * that follows it: while that turn runs, the loop is working, not waiting.
 */
export const waitsForAnswer = (awaitingAnswer: boolean | undefined, running: boolean) =>
  !!awaitingAnswer && !running;

/** `null` when the bar does not show: the goal is over (or there is none). */
export function standing(goal: GoalState | undefined, awaiting: boolean): Standing | null {
  if (!goal) return null;
  if (goal.phase === "running") return awaiting ? "ask" : goal.waiting ? "work" : "run";
  if (goal.phase !== "paused") return null;
  const { reason } = goal;
  return reason === "subscription" || reason === "waiting" || reason === "plan" || reason === "copilot"
    ? reason
    : "restart";
}

/** The fill of the gauge, 0 to 5, when a cap is set; any spending lights one. */
export function level(goal: GoalState): number | undefined {
  if (goal.cap_microusd === undefined || goal.cap_microusd <= 0) return undefined;
  const ratio = Math.min(1, goal.spent_microusd / goal.cap_microusd);
  return goal.spent_microusd > 0 ? Math.max(1, Math.ceil(ratio * 5)) : 0;
}

/** Subscription: no call had a price. */
export const subscription = (goal: GoalState) => goal.priced_calls === 0 && goal.unpriced_calls > 0;

/** The reasons a goal stops for, which have a title of their own. */
export const STOPS: readonly GoalReason[] = ["turns", "time", "cap", "errors", "no_progress", "stop"];

/** The bad ones: the provider failed, not the human nor a limit. */
export const failed = (reason?: GoalReason) => reason === "errors";

/** The phases in which the card says the goal is over. */
export const OVER: readonly GoalState["phase"][] = ["reported", "stopped", "done"];

export const hasCard = (goal: GoalState | undefined): goal is GoalState => !!goal && OVER.includes(goal.phase);

/**
 * Where the end card takes its place in the thread: the index of the item
 * after which it goes, the last one of the final turn of the goal. The goal
 * begins at the message of the human that is the objective; its turns are
 * counted from there (a turn that goes on below a message, `split`, is the
 * same turn), up to `goal.turn`. A turn after an answer of the human has no
 * nudge, so the nudges alone cannot say where it is; but each one sets the
 * count right, as the turns between a report and "Continue" are not the
 * goal's. The last turn with that number is the one. Without that message
 * (a goal started from a plan), the nudge numbered `goal.turn` starts the
 * final turn. Whatever follows (pieces, warnings, errors) belongs to it. When
 * neither is shown (summarized), the last turn that reported. If nothing is
 * found, -1: the card goes above the thread.
 */
export function cardAfter(items: readonly Item[], goal: GoalState): number {
  const last = items.length - 1;
  const objective = goal.objective.trim();
  const from = items.findLastIndex((i) => i.kind === "user" && i.text.trim() === objective);
  let start = -1;
  if (from >= 0) {
    let n = 0;
    for (let k = from + 1; k < items.length; k++) {
      const item = items[k];
      if (item.kind === "nudge") n = item.nudge.turn - 1;
      else if (item.kind === "turn" && !item.split && ++n === goal.turn) start = k;
    }
    // The first turn answers the objective itself.
    if (start < 0 && goal.turn <= 1) start = from;
  }
  if (start < 0 && goal.turn > 1) {
    start = items.findLastIndex((i) => i.kind === "nudge" && i.nudge.turn === goal.turn);
  }
  // The objective went into a summary: the turn where the bot reported ends the goal.
  if (start < 0 && goal.phase !== "stopped") {
    start = items.findLastIndex(
      (i) => i.kind === "turn" && i.blocks.some((b) => b.kind === "tool" && (b.name === GOAL_DONE || b.name === "plan_done")),
    );
  }
  // Still nothing: the goal ended before what is shown; the card goes on top, never at the bottom.
  if (start < 0) return -1;
  // The nudge or the message begins the turn that follows it.
  if (items[start].kind !== "turn" && items[start + 1]?.kind === "turn") start++;
  let end = start;
  while (end < last && ["turn", "warning", "error"].includes(items[end + 1].kind)) {
    if (items[end + 1].kind === "turn" && !(items[end + 1] as { split?: boolean }).split) break;
    end++;
  }
  return end;
}

/** The confetti: how many squares, how long, and the design tokens they take their colour from. */
export const CONFETTI = {
  count: 28,
  ms: 1000,
  tones: ["--accent", "--accent-text", "--info", "--learn-skill", "--learn-upgrade", "--tool-bots"],
} as const;

export interface Piece {
  x: number;
  dx: number;
  up: number;
  fall: number;
  delay: number;
  size: number;
  tone: number;
}

/** The squares of a burst, the same every time (no randomness: steady, testable). */
export function confettiPieces(): Piece[] {
  return Array.from({ length: CONFETTI.count }, (_, i) => {
    const side = i % 2 ? 1 : -1;
    const spread = 20 + ((i * 37) % 100);
    return {
      x: 10 + ((i * 29) % 81),
      dx: side * spread,
      up: -(30 + ((i * 17) % 50)),
      fall: 50 + ((i * 23) % 60),
      delay: (i * 13) % 160,
      size: i % 3 === 0 ? 8 : 6,
      tone: i % CONFETTI.tones.length,
    };
  });
}
