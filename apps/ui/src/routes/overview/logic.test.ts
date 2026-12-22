import { describe, expect, it } from "vitest";
import type { Conversation } from "../../lib/proto/Conversation";
import type { Pulse } from "../../lib/proto/Pulse";
import type { TaskInfo } from "../../lib/proto/TaskInfo";
import { asks, canRestart, canStop, elapsed, taskDuration, taskResult } from "./logic";

const pulse = (conversation: number, more: Partial<Pulse> = {}): Pulse => ({
  conversation,
  bot: "coder",
  state: "idle",
  ...more,
});
const conv = (id: number, unread = false): Conversation => ({
  id,
  bot: "writer",
  folder: null,
  title: "T",
  ...(unread ? { unread } : {}),
});
const task = (id: number, more: Partial<TaskInfo> = {}): TaskInfo => ({
  id,
  conversation: 1,
  caller: "coder",
  target: "writer",
  kind: "ask",
  state: "running",
  created: 1_000,
  ...more,
});

describe("asks", () => {
  it("lists what waits for the human, the most pressing first", () => {
    const list = asks(
      [
        pulse(1, { goal: "reported" }),
        pulse(2, { awaiting_answer: true, questions: 3 }),
        pulse(3, { state: "permission", permission: { call_id: "c", summary: "run ls", reason: "r" } }),
        pulse(4, { plan: "proposed" }),
        pulse(5, { plan: "reported" }),
        pulse(6, { goal: "paused" }),
        pulse(7, { goal: "running", plan: "approved" }),
      ],
      [conv(8, true), conv(9)],
    );
    expect(list.map((a) => [a.conversation, a.kind])).toEqual([
      [3, "permission"],
      [2, "questions"],
      [4, "plan_proposed"],
      [5, "plan_reported"],
      [1, "goal_reported"],
      [6, "goal_paused"],
      [8, "unread"],
    ]);
    expect(list[0]).toMatchObject({ callId: "c", detail: "run ls" });
    expect(list[1].count).toBe(3);
  });

  it("does not list as unread a conversation that already asks", () => {
    const list = asks([pulse(1, { plan: "proposed" })], [conv(1, true)]);
    expect(list.map((a) => a.kind)).toEqual(["plan_proposed"]);
  });

  it("is empty when nothing waits", () => {
    expect(asks([pulse(1, { state: "running" })], [conv(1)])).toEqual([]);
  });
});

describe("elapsed", () => {
  it("writes short durations", () => {
    expect(elapsed(-5000)).toBe("0s");
    expect(elapsed(42_900)).toBe("42s");
    expect(elapsed(185_000)).toBe("3m 05s");
    expect(elapsed(3_720_000)).toBe("1h 02m");
  });
});

describe("taskDuration", () => {
  it("measures from created to now while running", () => {
    expect(taskDuration(task(1, { created: 1_000 }), 43_000)).toBe("42s");
  });

  it("measures from created to ended once finished", () => {
    expect(taskDuration(task(1, { created: 1_000, ended: 186_000, state: "done" }), 999_999)).toBe("3m 05s");
  });

  it("never goes negative", () => {
    expect(taskDuration(task(1, { created: 5_000 }), 1_000)).toBe("0s");
  });
});

describe("taskResult", () => {
  it("returns empty when there is no result", () => {
    expect(taskResult(task(1))).toBe("");
  });

  it("collapses whitespace to one line", () => {
    expect(taskResult(task(1, { result: "line one\nline two\n\nline three" }))).toBe("line one line two line three");
  });

  it("truncates long results", () => {
    const long = "x".repeat(200);
    const result = taskResult(task(1, { result: long }), 120);
    expect(result.length).toBe(120);
    expect(result.endsWith("…")).toBe(true);
  });

  it("keeps short results whole", () => {
    expect(taskResult(task(1, { result: "ok" }))).toBe("ok");
  });
});

describe("canStop / canRestart", () => {
  it("only running tickets can be stopped", () => {
    expect(canStop(task(1, { state: "running" }))).toBe(true);
    expect(canStop(task(1, { state: "done" }))).toBe(false);
    expect(canStop(task(1, { state: "stopped" }))).toBe(false);
    expect(canStop(task(1, { state: "interrupted" }))).toBe(false);
  });

  it("only finished tickets can be restarted", () => {
    expect(canRestart(task(1, { state: "running" }))).toBe(false);
    expect(canRestart(task(1, { state: "done" }))).toBe(true);
    expect(canRestart(task(1, { state: "stopped" }))).toBe(true);
    expect(canRestart(task(1, { state: "interrupted" }))).toBe(true);
  });
});
