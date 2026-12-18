import { describe, expect, it } from "vitest";
import type { ToolBlock } from "../../lib/stores/transcript";
import { shownImage } from "./shown";

const id = "a".repeat(64);
const block = (over: Partial<ToolBlock>): ToolBlock => ({
  kind: "tool",
  callId: "c",
  name: "show_image",
  args: { path: "x.png", caption: " A box " },
  result: { content: `Shown to the user: my shot.png (image ${id})`, isError: false },
  ...over,
});

describe("shown images", () => {
  it("reads the id, the name and the caption from the call", () => {
    expect(shownImage(block({}))).toEqual({ id, name: "my shot.png", caption: "A box" });
  });

  it("has no caption when none was given", () => {
    expect(shownImage(block({ args: { path: "x.png" } }))?.caption).toBeUndefined();
    expect(shownImage(block({ args: null }))?.caption).toBeUndefined();
  });

  it("leaves the tool card while it runs, when it failed, or for another tool", () => {
    expect(shownImage(block({ result: undefined }))).toBeNull();
    expect(shownImage(block({ result: { content: "not an image", isError: true } }))).toBeNull();
    expect(shownImage(block({ name: "read" }))).toBeNull();
    expect(shownImage(block({ result: { content: "Shown to the user: x", isError: false } }))).toBeNull();
  });
});
