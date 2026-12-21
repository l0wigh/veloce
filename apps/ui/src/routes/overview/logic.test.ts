import { describe, expect, it } from "vitest";
import type { Conversation } from "../../lib/proto/Conversation";
import type { Pulse } from "../../lib/proto/Pulse";
import { asks, elapsed } from "./logic";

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
