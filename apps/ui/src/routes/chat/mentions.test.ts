import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  botEntries,
  commandEntries,
  fileEntries,
  modeCommand,
  MODES,
  insert,
  Latest,
  listKey,
  skillEntries,
  trigger,
} from "./mentions";
import { sends } from "./keys";

const key = (k: string, more: object = {}) => ({
  key: k,
  shiftKey: false,
  isComposing: false,
  keyCode: 0,
  ...more,
});

describe("the mode commands", () => {
  const both = [
    { name: "plan", detail: "p" },
    { name: "copilot", detail: "c" },
  ] as const;
  const listed = (query: string) => commandEntries(query, [...both]).map((e) => e.insert);

  it("are listed first for the slash, by prefix", () => {
    expect(commandEntries("", [...both])).toEqual([
      { kind: "skill", insert: "/plan", label: "plan", detail: "p" },
      { kind: "skill", insert: "/copilot", label: "copilot", detail: "c" },
    ]);
    expect(listed("pl")).toEqual(["/plan"]);
    expect(listed("CO")).toEqual(["/copilot"]);
    expect(listed("x")).toEqual([]);
    expect(commandEntries("", [])).toEqual([]);
  });

  it.each(MODES)("/%s is told apart from a word that merely starts like it", (mode) => {
    const read = (text: string) => modeCommand(text, MODES);
    expect(read(`/${mode}`)).toEqual({ mode, rest: "" });
    expect(read(`/${mode}  `)).toEqual({ mode, rest: "" });
    expect(read(`/${mode} add a CSV export`)).toEqual({ mode, rest: "add a CSV export" });
    expect(read(`/${mode}\nline one\nline two`)).toEqual({ mode, rest: "line one\nline two" });
    expect(read(`/${mode}ning now`)).toBeNull();
    expect(read(`please /${mode}`)).toBeNull();
    expect(read(mode)).toBeNull();
  });

  it("are plain text when the server cannot switch the mode", () => {
    expect(modeCommand("/copilot", ["plan"])).toBeNull();
    expect(modeCommand("/plan x", [])).toBeNull();
    expect(modeCommand("/other", MODES)).toBeNull();
  });
});

describe("triggers", () => {
  it("opens @ at the start and after a space, not inside a word", () => {
    expect(trigger("@sr", 3)).toEqual({ kind: "at", start: 0, query: "sr" });
    expect(trigger("look at @src/ma", 15)).toEqual({ kind: "at", start: 8, query: "src/ma" });
    expect(trigger("a\n@x", 4)?.start).toBe(2);
    expect(trigger("mail me@x.org", 13)).toBeNull();
    expect(trigger("@src done", 9)).toBeNull();
  });

  it("opens / only as the very first character", () => {
    expect(trigger("/rel", 4)).toEqual({ kind: "slash", start: 0, query: "rel" });
    expect(trigger("see /etc/hosts", 14)).toBeNull();
    expect(trigger("a /b", 4)).toBeNull();
    expect(trigger("/deploy now", 11)).toBeNull();
  });

  it("follows the caret, not the end", () => {
    expect(trigger("@ab cd", 2)?.query).toBe("a");
  });
});

describe("filtering", () => {
  it("lists the other bots, prefix first", () => {
    const names = ["main", "orion", "athena", "nova"];
    expect(botEntries(names, "main", "").map((e) => e.label)).toEqual(["orion", "athena", "nova"]);
    expect(botEntries(names, "main", "n").map((e) => e.label)).toEqual(["nova", "orion", "athena"]);
    expect(botEntries(names, "main", "ORI")[0].insert).toBe("@orion");
    expect(botEntries(names, "main", "zzz")).toEqual([]);
  });

  it("lists skills by name, with their description", () => {
    const skills = [
      { name: "deploy", description: "Ship it", builtin: false },
      { name: "veloce-basics", description: "How", builtin: true },
    ];
    expect(skillEntries(skills, "dep")).toEqual([
      { kind: "skill", insert: "/deploy", label: "deploy", detail: "Ship it" },
    ]);
    expect(skillEntries(skills, "").length).toBe(2);
  });

  it("marks the folders", () => {
    const [a, b] = fileEntries([
      { path: "src/", dir: true },
      { path: "a.rs", dir: false },
    ]);
    expect([a.insert, a.dir, b.insert, b.dir]).toEqual(["@src/", true, "@a.rs", false]);
  });
});

describe("insertion", () => {
  const [folder, file] = fileEntries([
    { path: "src/", dir: true },
    { path: "src/a.rs", dir: false },
  ]);

  it("puts a folder without a space, to go down into it", () => {
    const text = "see @sr";
    const out = insert(text, 7, trigger(text, 7)!, folder);
    expect(out).toEqual({ text: "see @src/", caret: 9 });
    expect(trigger(out.text, out.caret)?.query).toBe("src/");
  });

  it("puts a file with a space and closes the trigger", () => {
    const text = "@src/a";
    const out = insert(text, 6, trigger(text, 6)!, file);
    expect(out).toEqual({ text: "@src/a.rs ", caret: 10 });
    expect(trigger(out.text, out.caret)).toBeNull();
  });

  it("keeps the text after the caret and does not double a space", () => {
    const text = "@sr and more";
    expect(insert(text, 3, trigger(text, 3)!, file).text).toBe("@src/a.rs and more");
    const glued = "@srand";
    expect(insert(glued, 3, trigger(glued, 3)!, file).text).toBe("@src/a.rs and");
  });

  it("puts a skill at the start", () => {
    const [skill] = skillEntries([{ name: "deploy", description: "" }], "");
    const out = insert("/de", 3, trigger("/de", 3)!, skill);
    expect(out).toEqual({ text: "/deploy ", caret: 8 });
  });
});

describe("keys of the list", () => {
  it("moves, stays inside the list, picks and closes", () => {
    expect(listKey(key("ArrowDown"), 3, 0)).toEqual({ to: 1 });
    expect(listKey(key("ArrowDown"), 3, 2)).toEqual({ to: 2 });
    expect(listKey(key("ArrowUp"), 3, 0)).toEqual({ to: 0 });
    expect(listKey(key("Enter"), 3, 1)).toBe("pick");
    expect(listKey(key("Tab"), 3, 1)).toBe("pick");
    expect(listKey(key("Escape"), 3, 1)).toBe("close");
    expect(listKey(key("a"), 3, 1)).toBeNull();
    expect(listKey(key("Tab", { shiftKey: true }), 3, 1)).toBeNull();
  });

  it("leaves the keys alone when nothing is listed or a word is being composed", () => {
    expect(listKey(key("Enter"), 0, 0)).toBeNull();
    expect(listKey(key("Enter", { isComposing: true }), 3, 0)).toBeNull();
    expect(listKey(key("Enter", { keyCode: 229 }), 3, 0)).toBeNull();
  });

  it("takes Enter before it can send, even on a touch keyboard", () => {
    // The same key sends when no list is open ...
    expect(sends({ ...key("Enter"), ctrlKey: false, metaKey: false }, false)).toBe(true);
    // ... and with one, the list picks it first.
    expect(listKey(key("Enter"), 2, 0)).toBe("pick");
  });
});

describe("asking for files", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  const setup = () => {
    const calls: string[] = [];
    const answers: string[] = [];
    const waiting: ((v: string) => void)[] = [];
    const latest = new Latest<string>(
      (q) => {
        calls.push(q);
        return new Promise((resolve) => waiting.push(resolve));
      },
      (a) => answers.push(a),
      150,
    );
    return { calls, answers, waiting, latest };
  };

  it("asks at most once per 150 ms and only the last question", async () => {
    const { calls, latest } = setup();
    latest.ask("s");
    await vi.advanceTimersByTimeAsync(0);
    expect(calls).toEqual(["s"]);
    latest.ask("sr");
    latest.ask("src");
    await vi.advanceTimersByTimeAsync(100);
    expect(calls).toEqual(["s"]);
    await vi.advanceTimersByTimeAsync(60);
    expect(calls).toEqual(["s", "src"]);
  });

  it("ignores an answer that is out of date", async () => {
    const { answers, waiting, latest } = setup();
    latest.ask("a");
    await vi.advanceTimersByTimeAsync(0);
    latest.ask("ab");
    await vi.advanceTimersByTimeAsync(200);
    waiting[0]("for a");
    waiting[1]("for ab");
    await vi.advanceTimersByTimeAsync(0);
    expect(answers).toEqual(["for ab"]);
  });

  it("drops everything when cancelled", async () => {
    const { calls, answers, waiting, latest } = setup();
    latest.ask("a");
    await vi.advanceTimersByTimeAsync(0);
    latest.cancel();
    waiting[0]("late");
    await vi.advanceTimersByTimeAsync(500);
    expect(answers).toEqual([]);
    latest.ask("b");
    await vi.advanceTimersByTimeAsync(200);
    expect(calls).toEqual(["a", "b"]);
  });

  it("survives a failed call", async () => {
    const answers: string[] = [];
    const latest = new Latest<string>(
      () => Promise.reject(new Error("no")),
      (a) => answers.push(a),
    );
    latest.ask("x");
    await vi.advanceTimersByTimeAsync(0);
    expect(answers).toEqual([]);
  });
});
