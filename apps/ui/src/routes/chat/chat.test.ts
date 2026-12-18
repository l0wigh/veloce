import { describe as suite, expect, it } from "vitest";
import { prefs } from "../../lib/stores/prefs.svelte";
import { apply, empty, type ToolBlock, type Turn } from "../../lib/stores/transcript";
import { cost, lasted, tokens, truncated } from "./format";
import { pasted } from "./files";
import { sends } from "./keys";
import { follows } from "./scroll";
import { t as say } from "./messages";
import { awaitedLabel, botLabel, describe, lastChange, status, title } from "./tools";

suite("tools", () => {
  it("says what a call does", () => {
    prefs.locale = "en";
    expect(title(describe("shell", { command: "ls" }))).toBe("Run a command");
    expect(describe("shell", { command: "ls" }).target).toBe("ls");
    expect(title(describe("ask", { bot: "reviewer", question: "?" }))).toBe("Ask reviewer");
    expect(title(describe("mcp__x", null))).toBe("Use the tool mcp__x");
    expect(title(describe("constructor", null))).toBe("Use the tool constructor");
  });

  it("tells a subagent by its number", () => {
    prefs.locale = "en";
    expect(botLabel("dev")).toBe("dev");
    expect(botLabel("dev#2")).toBe("Subagent 2");
    expect(title(describe("subagent", { task: "look" }))).toBe("Subagent");
    expect(describe("subagent", { task: "look" }).target).toBe("look");
  });

  it("says what is waited for, commands and bots together", () => {
    const sentence = () =>
      say("awaited", { bots: [{ command: 1 }, "dev#1", "nova"].map(awaitedLabel).join(", ") });
    prefs.locale = "en";
    expect(sentence()).toBe("Answer expected from command #1, Subagent 1, nova");
    prefs.locale = "fr";
    expect(sentence()).toBe("Réponse attendue de la commande #1, Sous-agent 1, nova");
  });

  it("gives the state of a call", () => {
    const block: ToolBlock = { kind: "tool", callId: "1", name: "read", args: {} };
    expect(status(block, true)).toBe("running");
    expect(status(block, false)).toBe("stopped");
    expect(status({ ...block, result: { content: "x", isError: true } }, false)).toBe("failed");
    expect(
      status({ ...block, result: { content: "refused by the user", isError: true } }, false),
    ).toBe("refused");
  });

  it("finds the files changed by a reply, consulted bots included", () => {
    const t = empty("a");
    const call = (id: string, name: string) =>
      ({ type: "tool_call_requested", id: 1, call: { id, name, arguments: {} } }) as const;
    const result = (call_id: string, is_error = false) =>
      ({ type: "tool_result", id: 1, call_id, content: "", is_error }) as const;
    apply(t, call("r", "read"));
    apply(t, result("r"));
    apply(t, call("w", "write"));
    apply(t, result("w", true));
    const turn = () => t.items[0] as Turn;
    expect(lastChange(turn())).toBeNull();
    apply(t, call("a", "ask"));
    apply(t, { type: "delegated", id: 1, bot: "b", event: call("e", "edit") });
    apply(t, { type: "delegated", id: 1, bot: "b", event: result("e") });
    expect(lastChange(turn())).toBe("e");
  });
});

suite("figures", () => {
  it("shows cost and tokens", () => {
    prefs.locale = "en";
    expect(cost(0.0123)).toBe("$0.0123");
    expect(cost(1.5)).toBe("$1.50");
    expect(cost(0.00001)).toBe("< $0.0001");
    const usage = {
      input_tokens: 980,
      output_tokens: 440,
      cache_read_tokens: 900,
      cache_write_tokens: 0,
    };
    expect(tokens(usage)).toEqual({ total: "1,420", input: "980", output: "440" });
    expect(truncated("length")).toBe(true);
    expect(truncated("end_turn")).toBe(false);
  });
});

suite("composer", () => {
  const key = (more = {}) => ({
    key: "Enter",
    shiftKey: false,
    ctrlKey: false,
    metaKey: false,
    isComposing: false,
    keyCode: 13,
    ...more,
  });

  it("sends with Enter, but not on a touch keyboard", () => {
    expect(sends(key(), false)).toBe(true);
    expect(sends(key({ shiftKey: true }), false)).toBe(false);
    expect(sends(key({ isComposing: true }), false)).toBe(false);
    expect(sends(key({ key: "a" }), false)).toBe(false);
    expect(sends(key(), true)).toBe(false);
    expect(sends(key({ ctrlKey: true }), true)).toBe(true);
  });
});

suite("autoscroll", () => {
  const box = (scrollTop: number, scrollHeight = 1000) => ({
    scrollTop,
    scrollHeight,
    clientHeight: 400,
  });

  it("stops when the user scrolls up and resumes at the bottom", () => {
    expect(follows(true, 600, box(500))).toBe(false);
    expect(follows(false, 500, box(550))).toBe(false);
    expect(follows(false, 550, box(580))).toBe(true);
    // Content that grew is not the user scrolling.
    expect(follows(true, 600, box(600, 1400))).toBe(true);
  });
});

suite("pasted files", () => {
  const data = (text: string, ...names: string[]) =>
    ({
      files: names.map((name) => new File(["x"], name, { type: "image/png" })),
      getData: () => text,
    }) as unknown as DataTransfer;

  it("takes a screenshot or a copied file", () => {
    expect(pasted(data("", "image.png"))).toHaveLength(1);
    expect(pasted(data("/home/u/a.png", "a.png"))).toHaveLength(1);
  });

  it("leaves text copied with its picture to the field", () => {
    expect(pasted(data("Total\t12", "image.png"))).toEqual([]);
    expect(pasted(null)).toEqual([]);
  });
});

suite("thinking time", () => {
  it("is written with one decimal, in the language of the screen", () => {
    prefs.locale = "en";
    expect(lasted(2400)).toBe("2.4 s");
    prefs.locale = "fr";
    expect(lasted(2400)).toBe("2,4 s");
    expect(lasted(125_000)).toBe("2 min 05 s");
    prefs.locale = "en";
  });
});
