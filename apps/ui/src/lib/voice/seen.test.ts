import { describe, expect, it } from "vitest";
import type { Event } from "../proto/Event";
import { apply, empty, type Transcript } from "../stores/transcript";
import { seen } from "./seen";

const e = (event: Record<string, unknown>) => ({ turn: 1, bot: "koda", ...event }) as unknown as Event;
function after(...events: Record<string, unknown>[]): Transcript {
  const t = empty("koda");
  for (const event of events) apply(t, e(event));
  return t;
}
const started = { type: "message_start" };
const says = (text: string) => ({ type: "delta", text });
const call = { type: "tool_call_requested", call: { id: "c1", name: "shell", arguments: { command: "ls" } } };
const result = { type: "tool_result", call_id: "c1", content: "ok", is_error: false };

describe("seen", () => {
  it("knows nothing before the conversation is there", () => {
    expect(seen(undefined, false)).toEqual({ connected: false, loaded: 0, running: false, turn: null, tool: false, waiting: null });
  });
  it("follows the text, and only ever adds to it", () => {
    const steps = [
      [started, says("Je regar")],
      [started, says("Je regar"), says("de")],
      [started, says("Je regar"), says("de"), call],
      [started, says("Je regar"), says("de"), call, result],
      [started, says("Je regar"), says("de"), call, result, says("C'est bon.")],
    ].map((events) => seen(after(...events), true));
    expect(steps.map((s) => s.tool)).toEqual([false, false, true, false, false]);
    const texts = steps.map((s) => s.turn!.text);
    for (let i = 1; i < texts.length; i++) expect(texts[i].startsWith(texts[i - 1])).toBe(true);
    // Whole before the tool: it can be said without its final point.
    expect(texts[2]).toBe("Je regarde\n\n");
    expect(texts[4]).toBe("Je regarde\n\nC'est bon.");
    expect(steps[4].turn!.done).toBe(false);
  });
  it("sees what is asked on the screen", () => {
    const asks = { type: "permission_asked", call_id: "c1", summary: "ls", reason: "" };
    expect(seen(after(started, call, asks), true).waiting).toEqual({ id: "c1", kind: "permission" });
    expect(seen(after(started, call, asks, result), true).waiting).toBeNull();
  });
});
