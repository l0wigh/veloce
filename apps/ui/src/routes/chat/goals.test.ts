// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import type { GoalState } from "../../lib/proto/GoalState";
import type { Nudge } from "../../lib/proto/Nudge";
import { prefs } from "../../lib/stores/prefs.svelte";
import type { Item, Turn } from "../../lib/stores/transcript";
import {
  capText,
  cardAfter,
  CONFETTI,
  confettiPieces,
  confirmsPlan,
  hasCard,
  defaults,
  elapsedText,
  goalCommand,
  goalFree,
  level,
  liveElapsed,
  minutesText,
  nudgeParts,
  read,
  request,
  resumable,
  standing,
  subscription,
  typed,
  waitsForAnswer,
} from "./goals";
import { goalEntries } from "./mentions";
import { t } from "./messages";

beforeEach(() => (prefs.locale = "en"));

const goal = (over: Partial<GoalState> = {}): GoalState => ({
  objective: "Move the tests",
  phase: "running",
  turn: 4,
  max_turns: 20,
  spent_microusd: 0,
  priced_calls: 0,
  unpriced_calls: 0,
  started_ms: 0,
  elapsed_ms: 0,
  errors: 0,
  idle_turns: 0,
  ...over,
});

describe("starting a goal from a plan", () => {
  it("is free when no goal runs or is paused; a reported one gives way", () => {
    expect(goalFree(undefined)).toBe(true);
    for (const phase of ["reported", "stopped", "done"] as const) expect(goalFree(goal({ phase }))).toBe(true);
    for (const phase of ["running", "paused"] as const) expect(goalFree(goal({ phase }))).toBe(false);
    expect(goalFree(goal({ waiting: true }))).toBe(false);
  });
  it("is confirmed on the goal's card, not twice", () => {
    expect(confirmsPlan(goal({ phase: "reported", from_plan: true }))).toBe(true);
    // The plan is reported just before the goal: its key must not show in between.
    expect(confirmsPlan(goal({ from_plan: true }))).toBe(true);
    expect(confirmsPlan(goal({ phase: "stopped", from_plan: true }))).toBe(false);
    expect(confirmsPlan(goal({ phase: "reported" }))).toBe(false);
    expect(confirmsPlan(undefined)).toBe(false);
  });
  it("names the plan in the objective, in both languages", () => {
    expect(t("goal_plan_objective", { title: "Export CSV" })).toBe("Run the approved plan: Export CSV");
    prefs.locale = "fr";
    expect(t("goal_plan_objective", { title: "Export CSV" })).toBe("Exécuter le plan approuvé : Export CSV");
    expect(t("plan_approve_goal")).toBe("Approuver en objectif");
  });
});

describe("resuming a stopped goal", () => {
  it("is offered for every reason but the cap", () => {
    for (const reason of ["turns", "time", "errors", "no_progress", "stop"] as const) {
      expect(resumable(goal({ phase: "stopped", reason })), reason).toBe(true);
    }
    expect(resumable(goal({ phase: "stopped", reason: "cap" }))).toBe(false);
    const spent = { phase: "stopped", reason: "stop", cap_microusd: 10 } as const;
    expect(resumable(goal({ ...spent, spent_microusd: 10 }))).toBe(false);
    expect(resumable(goal({ ...spent, spent_microusd: 9 }))).toBe(true);
    for (const phase of ["running", "paused", "reported", "done"] as const) {
      expect(resumable(goal({ phase })), phase).toBe(false);
    }
  });
});

describe("live working time", () => {
  it("adds the time since the last state while running", () => {
    expect(liveElapsed(60_000, true, 1_000_000, 1_000_000)).toBe(60_000);
    expect(liveElapsed(60_000, true, 1_000_000, 1_042_000)).toBe(102_000);
    expect(elapsedText(liveElapsed(0, true, 0, 42_000))).toBe("42 s");
  });
  it("stays on the server's time when paused, waiting or stopped", () => {
    expect(liveElapsed(60_000, false, 1_000_000, 1_900_000)).toBe(60_000);
  });
  it("never goes back if the clock does", () => {
    expect(liveElapsed(60_000, true, 2_000, 1_000)).toBe(60_000);
  });
});

describe("the /goal command", () => {
  it("takes what follows it as the objective", () => {
    expect(goalCommand("/goal Move the tests")).toEqual({ rest: "Move the tests" });
    expect(goalCommand("  /goal  \n two lines\nof text ")).toEqual({ rest: "two lines\nof text" });
    expect(goalCommand("/goal")).toEqual({ rest: "" });
  });
  it("is not a longer word nor a middle of a message", () => {
    expect(goalCommand("/goals now")).toBeNull();
    expect(goalCommand("please /goal x")).toBeNull();
    expect(goalCommand("/plan x")).toBeNull();
  });
  it("is listed while it is being typed", () => {
    expect(goalEntries("", "d").map((e) => e.insert)).toEqual(["/goal"]);
    expect(goalEntries("go", "d")).toHaveLength(1);
    expect(goalEntries("pl", "d")).toHaveLength(0);
  });
});

describe("the limits of the window", () => {
  it("start with 20 turns, no cap and no time", () => {
    expect(request(defaults())).toEqual({ max_turns: 20 });
  });
  it("are the presets once chosen", () => {
    const l = defaults();
    l.turns = 50;
    l.cap = 10;
    l.minutes = 120;
    expect(request(l)).toEqual({ max_turns: 50, cap_usd: 10, max_minutes: 120 });
  });
  it("read what is typed in Other…, comma or point, bounds included", () => {
    const l = defaults();
    l.other.turns = l.other.cap = l.other.minutes = true;
    l.text = { turns: "200", cap: "7,5", minutes: "90" };
    expect(request(l)).toEqual({ max_turns: 200, cap_usd: 7.5, max_minutes: 90 });
    l.text.turns = "1";
    l.text.minutes = "5";
    expect(request(l)).toMatchObject({ max_turns: 1, max_minutes: 5 });
  });
  it("refuse a number out of its bounds", () => {
    const l = defaults();
    l.other.turns = true;
    for (const bad of ["0", "201", "12.5", "abc", ""]) {
      l.text.turns = bad;
      expect(read(l, "turns").problem, bad).toBe("turns");
      expect(request(l)).toBeNull();
    }
    const m = defaults();
    m.other.minutes = true;
    for (const bad of ["4", "1441", "x"]) {
      m.text.minutes = bad;
      expect(read(m, "minutes").problem, bad).toBe("minutes_range");
    }
    m.text.minutes = "";
    expect(read(m, "minutes").problem).toBe("minutes_empty");
    const c = defaults();
    c.other.cap = true;
    expect(read(c, "cap").problem).toBe("cap_empty");
    c.text.cap = "0";
    expect(read(c, "cap").problem).toBe("cap_positive");
  });
  it("count hours in the unit chosen", () => {
    const l = defaults();
    l.other.minutes = true;
    l.unit = "h";
    l.text.minutes = "24";
    expect(read(l, "minutes").value).toBe(1440);
    l.text.minutes = "25";
    expect(read(l, "minutes").problem).toBe("minutes_range");
    l.text.minutes = "1,5";
    expect(read(l, "minutes").value).toBe(90);
  });
  it("read a typed number strictly", () => {
    expect(typed(" 7,5 ")).toBe(7.5);
    expect(typed("1e3")).toBeNaN();
    expect(typed("-3")).toBeNaN();
  });
});

describe("the figures", () => {
  it("write durations", () => {
    expect(minutesText(45)).toBe("45 min");
    expect(minutesText(120)).toBe("2 h");
    expect(minutesText(90)).toBe("1 h 30");
    expect(elapsedText(42_000)).toBe("42 s");
    expect(elapsedText(27 * 60_000)).toBe("27 min");
  });
  it("write a cap without needless cents", () => {
    expect(capText(5)).toBe("$5");
    expect(capText(7.5)).toBe("$7.50");
  });
});

describe("the line of a nudge", () => {
  const nudge = (over: Partial<Nudge> = {}): Nudge => ({ turn: 4, max_turns: 20, text: "Keep working", ...over });
  it("shows the turn alone when no limit is set", () => {
    expect(nudgeParts(nudge())).toEqual({ turn: { n: 4, max: 20 }, extra: [] });
  });
  it("adds what was spent and the time, only if they are limited", () => {
    const parts = nudgeParts(
      nudge({ spent_microusd: 380_000, cap_microusd: 5_000_000, elapsed_minutes: 12, max_minutes: 120 }),
    );
    expect(parts.extra).toEqual(["$0.38 / $5", "12 min / 2 h"]);
    expect(nudgeParts(nudge({ elapsed_minutes: 12, max_minutes: 120 })).extra).toEqual(["12 min / 2 h"]);
  });
  it("carries what is missing as it was written, and nothing when it is blank", () => {
    expect(nudgeParts(nudge({ reason: " <b>Tests</b> are missing. " })).reason).toBe("<b>Tests</b> are missing.");
    expect(nudgeParts(nudge({ reason: "  " })).reason).toBeUndefined();
  });
});

describe("the bar", () => {
  it("shows while the goal runs or is paused, never when it is over", () => {
    expect(standing(undefined, false)).toBeNull();
    expect(standing(goal(), false)).toBe("run");
    for (const phase of ["reported", "stopped", "done"] as const) {
      expect(standing(goal({ phase }), false), phase).toBeNull();
    }
  });
  it("waits for the answer, which is read from the conversation", () => {
    expect(standing(goal(), true)).toBe("ask");
  });
  it("does not wait for an answer while the turn that follows it runs", () => {
    // `awaiting_answer` stays true in the database until the end of that turn.
    expect(standing(goal(), waitsForAnswer(true, true))).toBe("run");
    expect(standing(goal(), waitsForAnswer(true, false))).toBe("ask");
    expect(standing(goal(), waitsForAnswer(false, false))).toBe("run");
    expect(standing(goal(), waitsForAnswer(undefined, false))).toBe("run");
  });
  it("tells why it is paused", () => {
    expect(standing(goal({ phase: "paused", reason: "subscription" }), false)).toBe("subscription");
    expect(standing(goal({ phase: "paused", reason: "restart" }), false)).toBe("restart");
    expect(standing(goal({ phase: "paused", reason: "waiting" }), false)).toBe("waiting");
    expect(standing(goal({ phase: "paused", reason: "plan" }), false)).toBe("plan");
    expect(standing(goal({ phase: "paused", reason: "copilot" }), false)).toBe("copilot");
  });
  it("waits for work in the background, without counting the time", () => {
    expect(standing(goal({ waiting: true }), false)).toBe("work");
    // A question to the human comes first.
    expect(standing(goal({ waiting: true }), true)).toBe("ask");
    // Left over from a state that is no longer running.
    expect(standing(goal({ phase: "stopped", waiting: true }), false)).toBeNull();
  });
  it("lights the gauge only with a cap, one light as soon as something is spent", () => {
    expect(level(goal())).toBeUndefined();
    expect(level(goal({ cap_microusd: 5_000_000 }))).toBe(0);
    expect(level(goal({ cap_microusd: 5_000_000, spent_microusd: 10_000 }))).toBe(1);
    expect(level(goal({ cap_microusd: 5_000_000, spent_microusd: 2_600_000 }))).toBe(3);
    expect(level(goal({ cap_microusd: 5_000_000, spent_microusd: 9_000_000 }))).toBe(5);
  });
  it("calls a goal without priced calls a subscription", () => {
    expect(subscription(goal({ unpriced_calls: 3 }))).toBe(true);
    expect(subscription(goal({ unpriced_calls: 3, priced_calls: 1 }))).toBe(false);
    expect(subscription(goal())).toBe(false);
  });
});

const user = (key: string, text: string): Item => ({ kind: "user", key, text });
const nudge = (key: string, turn: number): Item => ({
  kind: "nudge",
  key,
  nudge: { turn, max_turns: 20, text: "t" },
});
const turn = (key: string): Item => ({ kind: "turn", key, bot: "a", status: "done", blocks: [] });

describe("cardAfter: the card goes after the last turn of the goal", () => {
  const items: Item[] = [
    user("u0", "Move the tests"),
    turn("t1"),
    nudge("n2", 2),
    turn("t2"),
    nudge("n3", 3),
    turn("t3"),
    { kind: "error", key: "e3", message: "boom" },
    user("u1", "thanks"),
    turn("t4"),
  ];
  it("sits after the turn of the last nudge, and its error", () => {
    expect(cardAfter(items, goal({ turn: 3, phase: "reported" }))).toBe(6);
    expect(cardAfter(items, goal({ turn: 2, phase: "stopped" }))).toBe(3);
  });
  it("stays there when messages follow", () => {
    const more = [...items, user("u2", "again"), turn("t5")];
    expect(cardAfter(more, goal({ turn: 3 }))).toBe(6);
  });
  it("takes the pieces of a split turn", () => {
    expect(cardAfter([user("u", "Move the tests"), turn("a"), { ...(turn("b") as Turn), split: true }, user("x", "y")], goal({ turn: 1 }))).toBe(2);
  });
  it("ends in the first turn: the message that is the objective", () => {
    expect(cardAfter(items, goal({ turn: 1 }))).toBe(1);
  });
  it("counts the turn that follows an answer of the human, which has no nudge", () => {
    const asked = [
      user("u0", "Move the tests"),
      turn("t1"),
      user("a", "go on"),
      turn("t2"),
      user("c", "after"),
      turn("t3"),
    ];
    expect(cardAfter(asked, goal({ turn: 2, phase: "done" }))).toBe(3);
    expect(cardAfter(asked, goal({ turn: 1, phase: "stopped" }))).toBe(1);
  });
  it("does not count the turns between a report and Continue", () => {
    const again = [
      user("u0", "Move the tests"),
      turn("t1"),
      user("q", "why this way?"),
      turn("chat"),
      user("q2", "and that?"),
      turn("chat2"),
      nudge("n2", 2),
      turn("t2"),
      user("a", "an answer"),
      turn("t3"),
      user("z", "thanks"),
      turn("chat3"),
    ];
    expect(cardAfter(again, goal({ turn: 1, phase: "reported" }))).toBe(1);
    expect(cardAfter(again, goal({ turn: 2, phase: "reported" }))).toBe(7);
    expect(cardAfter(again, goal({ turn: 3, phase: "reported" }))).toBe(9);
  });
  it("takes the nudge of this goal, not of an older one with the same number", () => {
    const two = [user("a", "old"), nudge("n", 2), turn("t"), user("b", "new"), nudge("m", 2), turn("s"), user("c", "x")];
    expect(cardAfter(two, goal({ turn: 2, objective: "new" }))).toBe(5);
  });
  it("goes above the thread, never at its end, when the start is not found", () => {
    expect(cardAfter(items, goal({ turn: 9 }))).toBe(-1);
    expect(cardAfter(items, goal({ turn: 1, objective: "unknown" }))).toBe(-1);
  });
  it("objective summarized: after the turn that reported, not after the later ones", () => {
    const reported = { ...(turn("r") as Turn), blocks: [{ kind: "tool", callId: "c", name: "plan_done", args: {} }] } as Turn;
    const after = [user("a", "fix"), reported, user("b", "install"), turn("t")];
    expect(cardAfter(after, goal({ turn: 2, phase: "done", objective: "summarized" }))).toBe(1);
  });
  it("has a card for reported, stopped and done, from a plan too", () => {
    expect(hasCard(goal({ phase: "running" }))).toBe(false);
    expect(hasCard(goal({ phase: "stopped" }))).toBe(true);
    expect(hasCard(goal({ phase: "reported", from_plan: true }))).toBe(true);
    expect(hasCard(goal({ phase: "done", from_plan: true }))).toBe(true);
  });
});

describe("confettiPieces", () => {
  it("are the same every time, square, inside the card, and of design tokens", () => {
    const pieces = confettiPieces();
    expect(pieces).toEqual(confettiPieces());
    expect(pieces).toHaveLength(CONFETTI.count);
    expect(pieces.every((p) => p.x >= 0 && p.x <= 100 && p.tone < CONFETTI.tones.length)).toBe(true);
    expect(CONFETTI.tones.every((n) => n.startsWith("--"))).toBe(true);
    expect(Math.max(...pieces.map((p) => p.delay)) + CONFETTI.ms).toBeLessThan(1300);
  });
});
