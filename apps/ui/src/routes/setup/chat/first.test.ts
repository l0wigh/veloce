import { describe, expect, it, vi } from "vitest";
import type { Message } from "../../../lib/proto/Message";
import { apply, empty, fromHistory, type Transcript } from "../../../lib/stores/transcript";
import { parse } from "../flow.svelte";
import { explains, failure, once, untouched } from "./first";

type Event = Parameters<typeof apply>[1];

function run(t: Transcript, ...events: object[]) {
  for (const event of events) apply(t, event as Event);
  return t;
}

const asked = (text = "Bonjour") => ({ type: "user_message", text });
const start = (id: number) => ({ type: "message_start", id, bot: "velo" });
const delta = (id: number, text: string) => ({ type: "delta", id, text });
const end = (id: number) => ({ type: "message_end", id, usage: {}, cost_partial: false });
const broke = (id: number) => ({ type: "error", id, message: "clé refusée" });
const user = (text: string): Message => ({ role: "user", content: [{ type: "text", text }] });

describe("the welcome", () => {
  it("stands only for an empty conversation", () => {
    expect(untouched(empty("velo"))).toBe(true);
    expect(untouched(run(empty("velo"), asked()))).toBe(false);
    expect(untouched({ items: [], running: false, summary: "…" })).toBe(false);
  });
});

describe("a failed first message", () => {
  it("offers to send it again", () => {
    const t = run(empty("velo"), asked(), start(1), broke(1));
    expect(failure(t)).toMatchObject({ message: { text: "Bonjour" }, silent: false });
  });

  it("is found when the error comes before any turn", () => {
    const t = run(empty("velo"), asked(), { type: "error", id: 1, message: "no" });
    expect(failure(t)?.message).toEqual({ text: "Bonjour" });
  });

  it("changes its key with each new failure", () => {
    const t = run(empty("velo"), asked(), start(1), broke(1));
    const first = failure(t)!.key;
    run(t, asked(), start(2));
    expect(failure(t)).toBeNull();
    run(t, broke(2));
    expect(failure(t)!.key).not.toBe(first);
  });

  it("is over once a reply succeeded, and stays so", () => {
    const t = run(empty("velo"), asked(), start(1), broke(1), asked(), start(2), delta(2, "Oui"), end(2));
    expect(failure(t)).toBeNull();
    run(t, asked("encore"), start(3), broke(3));
    expect(failure(t)).toBeNull();
    expect(failure({ ...run(empty(), asked(), start(1), broke(1)), summary: "…" })).toBeNull();
  });

  it("is not a turn the user stopped", () => {
    expect(failure(run(empty("velo"), asked(), start(1), { type: "cancelled", id: 1 }))).toBeNull();
    expect(failure(run(empty("velo"), asked(), { type: "cancelled", id: 1 }))).toBeNull();
  });

  it("is told after a reload, where the error is not stored", () => {
    expect(failure(fromHistory("velo", [user("Bonjour")]))).toMatchObject({
      message: { text: "Bonjour" },
      silent: true,
    });
    const answered = fromHistory("velo", [
      user("Bonjour"),
      { role: "assistant", content: [{ type: "text", text: "Salut" }] },
    ]);
    expect(failure(answered)).toBeNull();
    expect(failure({ ...fromHistory("velo", [user("Bonjour")]), running: true })).toBeNull();
  });

  it("is not sent again without one of its files", () => {
    const t = fromHistory("velo", [{ role: "user", content: [{ type: "text", text: "[attachment missing: a.txt]" }] }]);
    expect(failure(t)?.message).toBeNull();
  });
});

describe("the first permission", () => {
  it("is explained in the first conversation only, and once", () => {
    const saved = { ...parse(null), conversation: 3 };
    expect(explains(saved, 3)).toBe(true);
    expect(explains(saved, 4)).toBe(false);
    expect(explains({ ...saved, permissionSeen: true }, 3)).toBe(false);
    // Installed before the assistant; read again after a reload.
    expect(explains(parse(null), 3)).toBe(false);
    expect(explains(parse(JSON.stringify({ conversation: 3, permissionSeen: true })), 3)).toBe(false);
  });
});

describe("sending once", () => {
  it("ignores a second click, and allows another try after a failure", async () => {
    const single = once();
    const send = vi.fn(async () => {});
    const both = await Promise.all([single("a", send), single("a", send)]);
    expect(both).toEqual([true, false]);
    expect(send).toHaveBeenCalledTimes(1);
    await expect(single("b", () => Promise.reject(new Error("off")))).rejects.toThrow("off");
    expect(await single("b", send)).toBe(true);
  });
});
