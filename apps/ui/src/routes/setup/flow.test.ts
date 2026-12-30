import { describe, expect, it } from "vitest";
import { EMPTY, parse, reachable } from "./flow.svelte";

describe("what is kept of the assistant", () => {
  it("is empty when nothing, or nothing readable, is stored", () => {
    for (const raw of [null, "", "{", "null", "3", '"a"', "[]"]) expect(parse(raw)).toEqual(EMPTY);
  });
  it("replaces each wrong field by its default and keeps the others", () => {
    const raw = JSON.stringify({
      status: "left", step: "nowhere", provider: 3, conversation: "1", cardDone: ["voice", 2],
    });
    expect(parse(raw)).toEqual({ ...EMPTY, status: "left", cardDone: ["voice"] });
  });
  it("comes back as it was stored", () => {
    const saved = {
      ...EMPTY, status: "done" as const, step: "bot" as const, provider: "p", bot: "b", conversation: 4,
    };
    expect(parse(JSON.stringify(saved))).toEqual(saved);
  });
});

describe("the step shown", () => {
  it("is the welcome without a known step", () => {
    expect(reachable(undefined, EMPTY)).toBe("welcome");
    expect(reachable("else", EMPTY)).toBe("welcome");
  });
  it("needs a provider after the choice", () => {
    expect(reachable("connect", EMPTY)).toBe("choose");
    expect(reachable("bot", { ...EMPTY, provider: "p" })).toBe("bot");
  });
});
