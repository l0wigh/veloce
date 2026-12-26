import { describe, expect, it } from "vitest";
import type { Block, ToolBlock } from "../../lib/stores/transcript";
import { changes, placeOf, segments } from "./steps";

const tool = (over: Partial<ToolBlock> = {}): ToolBlock => ({
  kind: "tool",
  callId: "c1",
  name: "read",
  args: { path: "a.ts" },
  ...over,
});
const none = () => false;
const ok = { content: "ok", isError: false };

describe("placeOf", () => {
  it("groups reflections, ordinary tools and lessons", () => {
    expect(placeOf({ kind: "reasoning", text: "x" }, true, none)).toBe("step");
    expect(placeOf({ kind: "learned", summary: "x" }, false, none)).toBe("step");
    expect(placeOf(tool({ result: ok }), false, none)).toBe("step");
    expect(placeOf(tool(), true, none)).toBe("step");
  });

  it("leaves in the open what is said or needs the human", () => {
    const shown: Block[] = [
      { kind: "text", text: "hi" },
      { kind: "warning", message: "w" },
      { kind: "error", message: "e" },
      { kind: "compacted", messages: 2 },
      tool({ permission: { summary: "", reason: "", waiting: true } }),
      tool({ result: { content: "boom", isError: true } }),
    ];
    for (const block of shown) expect(placeOf(block, true, none)).toBe("shown");
    expect(placeOf(tool({ result: ok }), false, () => true)).toBe("shown");
  });

  it("keeps the work in the background in sight, even before its bot says anything", () => {
    const background = { ticket: 1, over: false } as ToolBlock["background"];
    expect(placeOf(tool({ name: "ask", result: ok, background }), true, none)).toBe("shown");
  });

  it("keeps a call to another bot out of the group", () => {
    const delegated = { kind: "turn" as const, key: "t", bot: "b", status: "done" as const, blocks: [] };
    expect(placeOf(tool({ name: "ask", result: ok, delegated }), false, none)).toBe("shown");
  });
});

describe("segments", () => {
  it("keeps the order between texts and runs of steps", () => {
    expect(segments(["step", "step", "shown", "step", "hidden", "step", "shown"])).toEqual([
      { kind: "group", key: 0, indexes: [0, 1] },
      { kind: "block", key: 2, index: 2 },
      { kind: "group", key: 3, indexes: [3, 5] },
      { kind: "block", key: 6, index: 6 },
    ]);
  });
});

describe("changes", () => {
  const edit = (over: Partial<ToolBlock> = {}) =>
    tool({ name: "edit", args: { path: "a.ts", old: "x", new: "y\nz" }, result: ok, ...over });

  it("counts each successfully changed file once", () => {
    expect(changes([edit(), edit({ callId: "c2" }), edit({ result: undefined }), tool({ result: ok })])).toEqual({
      files: [{ path: "a.ts", added: 4, removed: 2 }],
      more: 0,
    });
  });

  it("takes two ways to write a path for one file", () => {
    const other = edit({ callId: "c2", args: { path: "./a.ts", old: "x", new: "y" } });
    expect(changes([edit(), other]).files).toEqual([{ path: "a.ts", added: 3, removed: 2 }]);
  });

  it("goes by what the server saw, never twice, consulted bots included", () => {
    const file = { path: "b.ts", kind: "modified" as const, added: 7, removed: 1 };
    const changed = { files: [file], more: 2, shared: false };
    const inner = { kind: "turn" as const, key: "t", bot: "b", status: "done" as const, blocks: [edit({ changed })] };
    const sed = tool({ name: "shell", result: { content: "exit 1", isError: true }, changed });
    expect(changes([sed, tool({ name: "ask", result: ok, delegated: inner })])).toEqual({
      files: [{ path: "b.ts", added: 14, removed: 2 }],
      more: 4,
    });
    // A `write` that changed nothing says so.
    expect(changes([edit({ changed: { files: [], more: 0, shared: false } })]).files).toEqual([]);
  });
});
