import { describe, expect, it } from "vitest";
import type { Item, ToolBlock } from "../../lib/stores/transcript";
import { artifacts, sentFile, shownImage } from "./shown";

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

describe("shown artifacts", () => {
  const html = (n: string, over: Partial<ToolBlock> = {}): ToolBlock => ({
    kind: "tool",
    callId: `c${n}`,
    name: "show_html",
    args: {},
    result: { content: `Shown to the user: Chart (artifact ${n.repeat(64)})`, isError: false },
    ...over,
  });
  const turn = (...blocks: ToolBlock[]) =>
    ({ kind: "turn", key: blocks[0].callId, blocks }) as unknown as Item;

  it("numbers the versions of a name, in the order of the thread", () => {
    const found = artifacts([turn(html("a")), turn(html("b"), html("c"))]);
    expect(found.get("ca")).toMatchObject({ id: "a".repeat(64), name: "Chart", version: 1, latest: 3 });
    expect(found.get("cb")).toMatchObject({ version: 2, latest: 3 });
    expect(found.get("cc")).toMatchObject({ version: 3, latest: 3 });
  });
  it("counts the names apart, and not what failed or is still running", () => {
    const other = html("d", { result: { content: `Shown to the user: Other (artifact ${"d".repeat(64)})`, isError: false } });
    const failed = html("e", { result: { content: "too large", isError: true } });
    const running = html("f", { result: undefined });
    const found = artifacts([turn(html("a"), other, failed, running)]);
    expect([...found.keys()]).toEqual(["ca", "cd"]);
    expect(found.get("cd")).toMatchObject({ name: "Other", version: 1, latest: 1 });
    expect(found.get("ca")?.latest).toBe(1);
  });
  it("ignores another tool that says the same", () => {
    expect(artifacts([turn(html("a", { name: "show_image" }))]).size).toBe(0);
  });
});

describe("sent files", () => {
  const sent = (over: Partial<ToolBlock> = {}): ToolBlock => ({
    kind: "tool",
    callId: "c",
    name: "send_file",
    args: { path: "out/report.zip", caption: " the report " },
    result: { content: `Sent to the user: report.zip (file ${id})`, isError: false },
    ...over,
  });

  it("reads the id, the name and the caption from the call", () => {
    expect(sentFile(sent())).toEqual({ id, name: "report.zip", caption: "the report" });
    expect(sentFile(sent({ args: { path: "x" } }))?.caption).toBeUndefined();
  });
  it("keeps a name with spaces and parentheses", () => {
    const content = `Sent to the user: a (1) b.txt (file ${id})`;
    expect(sentFile(sent({ result: { content, isError: false } }))?.name).toBe("a (1) b.txt");
  });
  it("leaves the tool card while it runs, when it failed, or for another tool", () => {
    expect(sentFile(sent({ result: undefined }))).toBeNull();
    expect(sentFile(sent({ result: { content: "not a file", isError: true } }))).toBeNull();
    expect(sentFile(sent({ name: "show_image" }))).toBeNull();
    expect(sentFile(sent({ result: { content: "Sent to the user: x", isError: false } }))).toBeNull();
  });
  it("does not take what show_image or show_html say, nor the reverse", () => {
    const shown = { content: `Shown to the user: x.png (image ${id})`, isError: false };
    expect(sentFile(sent({ result: shown }))).toBeNull();
    expect(shownImage(block({ result: { content: `Sent to the user: x (file ${id})`, isError: false } }))).toBeNull();
  });
});
