import { describe, expect, it } from "vitest";
import { apply, empty, pendingPermissions, type Turn } from "../../lib/stores/transcript";
import { diffLines } from "./diff";
import { missing, parts } from "./input";
import { judgeOf, keyOf, pick, remaining } from "./queue";
import { why } from "./reasons";
import { visible } from "./visible";

const show = (lines: ReturnType<typeof diffLines>) => lines.map((l) => l.sign + l.text);

describe("visible", () => {
  it("writes out what hides or reorders text", () => {
    expect(visible("rm \u202Egnp.exe\u200B")).toBe("rm ⟨U+202E⟩gnp.exe⟨U+200B⟩");
    expect(visible("a\rb\r\nc\u001b[2K\u{E0041}")).toBe("a⟨U+000D⟩b\nc⟨U+001B⟩[2K⟨U+E0041⟩");
    expect(visible("é\t\n😀")).toBe("é\t\n😀");
    // In a command, what looks like a space and is not one is written out.
    expect(visible("echo a\u00A0# ; rm b", true)).toBe("echo a⟨U+00A0⟩# ; rm b");
    expect(visible("a\u3000b\u2800c", true)).toBe("a⟨U+3000⟩b⟨U+2800⟩c");
    expect(visible("Bonjour\u00A0!")).toBe("Bonjour\u00A0!");
  });
});

describe("diff", () => {
  it("keeps every line of both sides", () => {
    expect(show(diffLines("a\nb\nc", "a\nB\nc\nd"))).toEqual([" a", "-b", "+B", " c", "+d"]);
    expect(show(diffLines("", "x\n\ny"))).toEqual(["+x", "+", "+y"]);
    expect(show(diffLines("x", ""))).toEqual(["-x"]);
  });

  it("stays complete on huge files", () => {
    const a = Array.from({ length: 1500 }, (_, i) => `a${i}`).join("\n");
    const b = Array.from({ length: 1500 }, (_, i) => `b${i}`).join("\n");
    expect(diffLines(a, b)).toHaveLength(3000);
  });
});

describe("parts", () => {
  it("shows every argument, in full", () => {
    const long = "x".repeat(100_000);
    expect(parts("shell", { command: long, extra: 3 })).toEqual([
      { kind: "text", label: "command", text: long, exact: true },
      { kind: "text", label: "extra", text: "3", exact: false },
    ]);
    const write = parts("write", { content: "a\nb", path: "f" });
    expect(write.map((p) => p.label)).toEqual(["path", "content"]);
    expect(parts("edit", { path: "f", old: "a", new: "b" })[1]).toMatchObject({ kind: "diff" });
    expect(parts("write", { path: "f", content: 1 })[1]).toMatchObject({ text: "1" });
    expect(parts("x", null)).toEqual([]);
    expect(parts("x", [1])).toHaveLength(1);
  });
});

describe("missing arguments", () => {
  it("never lets a file be changed unseen", () => {
    expect(missing("write", null)).toBe("refuse");
    expect(missing("edit", null)).toBe("refuse");
    expect(missing("memory_save", null)).toBe("warn");
    expect(missing("shell", null)).toBe("complete");
    expect(missing("write", { path: "f", content: "" })).toBe("complete");
  });
});

describe("queue", () => {
  const a = { conversation: 1, callId: "a", expiresAt: 200 };
  const b = { conversation: 2, callId: "a", expiresAt: 100 };

  it("keeps the one shown, then takes the most urgent", () => {
    expect(pick([a, b])).toBe(b);
    expect(pick([a, b], keyOf(a))).toBe(a);
    expect(pick([a], keyOf(b))).toBe(a);
    expect(pick([], keyOf(a))).toBeUndefined();
  });

  it("counts down", () => {
    expect(remaining(600, 0)).toBe("10:00");
    expect(remaining(600, 18_000)).toBe("9:42");
    expect(remaining(600, 700_000)).toBe("0:00");
  });

  it("finds requests and verdicts of consulted bots at any depth", () => {
    const t = empty("a");
    const ask = (name: string) =>
      ({ type: "tool_call_requested", id: 1, call: { id: name, name, arguments: {} } }) as const;
    apply(t, ask("ask"));
    apply(t, {
      type: "delegated",
      id: 1,
      bot: "b",
      event: { type: "delegated", id: 2, bot: "c", event: {
        type: "judged", id: 3, call_id: "deep", allowed: false, reason: "unsure",
      } },
    });
    apply(t, {
      type: "delegated",
      id: 1,
      bot: "b",
      event: { type: "delegated", id: 2, bot: "c", event: {
        type: "permission_asked", id: 3, call_id: "deep", summary: "shell ls", reason: "shell command",
      } },
    });
    expect(pendingPermissions(t)).toMatchObject([{ callId: "deep" }]);
    expect(judgeOf(t.items as Turn[], "deep")).toBe("unsure");
  });

  it("says why in plain words", () => {
    expect(why("shell command")).toContain("command");
    expect(why("shell command")).not.toBe("shell command");
    expect(why("toString")).toBe("toString");
  });
});
