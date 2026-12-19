// @vitest-environment jsdom
import { describe, expect, it } from "vitest";
import type { ContentPart } from "../../lib/proto/ContentPart";
import type { Message } from "../../lib/proto/Message";
import type { Question } from "../../lib/proto/Question";
import { apply, fromHistory } from "../../lib/stores/transcript";
import {
  allOk,
  blank,
  blankForm,
  check,
  choiceAt,
  parseNumber,
  pick,
  reply,
  replies,
  said,
  series,
  typing,
} from "./questions";

const q = (extra: Partial<Question>): Question => ({
  title: "Which?",
  kind: "single",
  other: false,
  ...extra,
});
const single = q({
  options: [{ label: "CSV" }, { label: "JSON" }],
  recommended: "CSV",
  other: true,
});
const multi = q({
  kind: "multi",
  options: [{ label: "a" }, { label: "b" }, { label: "c" }],
  min: 1,
  max: 2,
  other: true,
});
const num = q({ kind: "number", min: 10, max: 500, unit: "lines", default: 50 });
const confirm = q({ kind: "confirm", optional: true });
const text = q({ kind: "text", optional: true });

const asked: Question[] = [single, multi, confirm];

const msg = (role: Message["role"], ...content: ContentPart[]): Message => ({ role, content });
const call = (id: string): ContentPart => ({
  type: "tool_call",
  id,
  name: "ask_user",
  arguments: { questions: [] },
});
const result = (id: string, is_error = false): ContentPart => ({
  type: "tool_result",
  call_id: id,
  content: "Questions shown to the user.",
  is_error,
});
const known = (...ids: string[]) => ids.map((call_id) => ({ call_id, questions: asked }));

describe("where a series stands", () => {
  it("waits while no message of the human came after it", () => {
    const t = fromHistory(
      "bot",
      [msg("user", { type: "text", text: "go" }), msg("assistant", call("c1")), msg("tool", result("c1"))],
      [],
      [],
      known("c1"),
    );
    expect([...series(t).values()]).toMatchObject([{ callId: "c1", standing: "pending" }]);
  });

  it("is answered when the next message holds its replies, and then shows them", () => {
    const replied = [{ type: "confirm" as const, yes: true }];
    const t = fromHistory(
      "bot",
      [
        msg("user", { type: "text", text: "go" }),
        msg("assistant", call("c1")),
        msg("tool", result("c1")),
        msg("user", { type: "replies", call_id: "c1", replies: replied, text: "Answers…" }),
      ],
      [],
      [],
      known("c1"),
    );
    expect(series(t).get("c1")).toMatchObject({ standing: "answered", replies: replied });
    const last = t.items.at(-1);
    expect(last).toMatchObject({ kind: "user", replied: { callId: "c1" } });
  });

  it("is left without an answer by a message written instead, or by replies to another series", () => {
    const t = fromHistory(
      "bot",
      [
        msg("assistant", call("c1")),
        msg("tool", result("c1")),
        msg("user", { type: "text", text: "just JSON" }),
        msg("assistant", call("c2")),
        msg("tool", result("c2")),
        msg("user", { type: "replies", call_id: "c1", replies: [], text: "x" }),
      ],
      [],
      [],
      known("c1", "c2"),
    );
    const all = series(t);
    expect(all.get("c1")?.standing).toBe("unanswered");
    expect(all.get("c2")?.standing).toBe("unanswered");
  });

  it("is not a series when its call was refused, or the server did not give its questions", () => {
    const history = [msg("assistant", call("c1")), msg("tool", result("c1", true))];
    expect(series(fromHistory("bot", history, [], [], known("c1"))).size).toBe(0);
    const ok = [msg("assistant", call("c1")), msg("tool", result("c1"))];
    expect(series(fromHistory("bot", ok)).size).toBe(0);
  });

  it("is shown by the live events, and answered by the message every window receives", () => {
    const t = fromHistory("bot", []);
    apply(t, { type: "user_message", text: "go" });
    apply(t, { type: "tool_call_requested", id: 1, call: { id: "c1", name: "ask_user", arguments: {} } });
    apply(t, { type: "questions", call_id: "c1", questions: asked });
    apply(t, { type: "tool_result", id: 1, call_id: "c1", content: "shown", is_error: false });
    apply(t, { type: "message_end", id: 1, usage: { input: 0, output: 0, cache_read: 0, cache_write: 0 } } as never);
    expect(series(t).get("c1")?.standing).toBe("pending");
    apply(t, {
      type: "user_message",
      text: "Answers…",
      call_id: "c1",
      replies: [{ type: "delegated" }, { type: "delegated" }, { type: "skipped" }],
    });
    expect(series(t).get("c1")).toMatchObject({ standing: "answered" });
    expect(series(t).get("c1")?.replies).toHaveLength(3);
  });
});

describe("the form", () => {
  it("never starts with a choice made, not even the recommended one", () => {
    const f = blank(single);
    expect(f.picked).toEqual([]);
    expect(check(single, f).ok).toBe(false);
    expect(blank(num).text).toBe("50");
    expect(blank(text).text).toBe("");
  });

  it("chooses one option, or the free answer, and toggles for a multiple question", () => {
    let f = pick(single, blank(single), { option: "JSON" });
    f = pick(single, f, { option: "CSV" });
    expect(f.picked).toEqual(["CSV"]);
    f = pick(single, f, { other: true });
    expect(f).toMatchObject({ picked: [], other: true });
    let m = pick(multi, blank(multi), { option: "c" });
    m = pick(multi, m, { option: "a" });
    m = pick(multi, m, { option: "c" });
    expect(m.picked).toEqual(["a"]);
    m = pick(multi, m, { other: true });
    expect(m.other).toBe(true);
    m = pick(multi, m, { other: true });
    expect(m.other).toBe(false);
  });

  it("counts the free answer for one choice, once it says something", () => {
    let f = pick(multi, blank(multi), { option: "a" });
    f = pick(multi, f, { other: true });
    // Chosen and empty: not an answer yet.
    expect(check(multi, f)).toMatchObject({ ok: false, count: 1 });
    f = { ...f, otherText: " z " };
    expect(check(multi, f)).toMatchObject({ ok: true, count: 2 });
    f = pick(multi, f, { option: "b" });
    expect(check(multi, f)).toMatchObject({
      ok: false,
      count: 3,
      problem: { code: "many", n: 3, max: 2 },
    });
    // A single question: the free answer alone.
    const s = { ...pick(single, blank(single), { other: true }), otherText: "XML" };
    expect(check(single, s).ok).toBe(true);
    expect(reply(single, s)).toEqual({ type: "choices", selected: [], other: "XML" });
  });

  it("does not ask for more than the server allows for a multiple question", () => {
    const m = q({ ...multi, min: 2, max: 3 });
    const one = pick(m, blank(m), { option: "a" });
    expect(check(m, one)).toMatchObject({ ok: false, count: 1 });
    expect(check(m, pick(m, one, { option: "b" })).ok).toBe(true);
  });

  it("checks a number against its bounds, with a comma or a point", () => {
    const f = (text: string) => check(num, { ...blank(num), text });
    expect(f("50").ok).toBe(true);
    expect(f("12,5").ok).toBe(true);
    expect(f("")).toEqual({ ok: false });
    expect(f("abc")).toMatchObject({ ok: false, problem: { code: "nan" } });
    expect(f("12abc").ok).toBe(false);
    expect(f("800")).toMatchObject({ ok: false, problem: { code: "range", min: 10, max: 500 } });
    expect(f("9").ok).toBe(false);
    expect(parseNumber(" -3,5 ")).toBe(-3.5);
    expect(parseNumber("1e5")).toBeNull();
    expect(reply(num, { ...blank(num), text: "12,5" })).toEqual({ type: "number", value: 12.5 });
  });

  it("requires a text unless it is optional, and passes an empty optional one", () => {
    const required = q({ kind: "text" });
    expect(check(required, blank(required)).ok).toBe(false);
    expect(check(required, { ...blank(required), text: "  " }).ok).toBe(false);
    expect(check(required, { ...blank(required), text: "hi" }).ok).toBe(true);
    expect(check(text, blank(text)).ok).toBe(true);
    expect(reply(text, blank(text))).toEqual({ type: "skipped" });
    expect(reply(text, { ...blank(text), text: "hi" })).toEqual({ type: "text", text: "hi" });
  });

  it("lets the bot decide on any question, and skips only an optional one", () => {
    const decide = { ...blank(single), mode: "decide" as const };
    expect(check(single, decide).ok).toBe(true);
    expect(reply(single, decide)).toEqual({ type: "delegated" });
    const skip = { ...blank(single), mode: "skip" as const };
    expect(check(single, skip).ok).toBe(false);
    expect(check(confirm, { ...blank(confirm), mode: "skip" }).ok).toBe(true);
    expect(reply(confirm, { ...blank(confirm), mode: "skip" })).toEqual({ type: "skipped" });
    // Choosing again leaves the mode.
    expect(pick(single, decide, { option: "CSV" }).mode).toBe("");
  });

  it("builds the replies in the order of the questions and of the options", () => {
    const form = blankForm(asked);
    form[0] = pick(single, form[0], { option: "JSON" });
    form[1] = pick(multi, pick(multi, form[1], { option: "c" }), { option: "a" });
    expect(allOk(asked, form)).toBe(false);
    form[2] = pick(confirm, form[2], { yes: false });
    expect(allOk(asked, form)).toBe(true);
    expect(replies(asked, form)).toEqual([
      { type: "choices", selected: ["JSON"] },
      { type: "choices", selected: ["a", "c"] },
      { type: "confirm", yes: false },
    ]);
  });

  it("maps the number keys to the options, then the free answer; yes and no for a confirm", () => {
    expect(choiceAt(single, 1)).toEqual({ option: "CSV" });
    expect(choiceAt(single, 2)).toEqual({ option: "JSON" });
    expect(choiceAt(single, 3)).toEqual({ other: true });
    expect(choiceAt(single, 4)).toBeNull();
    expect(choiceAt(q({ ...single, other: false }), 3)).toBeNull();
    expect(choiceAt(confirm, 1)).toEqual({ yes: true });
    expect(choiceAt(confirm, 2)).toEqual({ yes: false });
    expect(choiceAt(text, 1)).toBeNull();
  });
});

describe("what was answered, in words", () => {
  const word = (w: string) => `<${w}>`;
  it("reads each kind of reply", () => {
    expect(said(single, { type: "choices", selected: ["CSV"], other: "x" }, word).text).toBe("CSV, x");
    expect(said(single, { type: "choices", selected: [] }, word).text).toBe("<empty>");
    expect(said(num, { type: "number", value: 50 }, word).text).toBe("50 lines");
    expect(said(confirm, { type: "confirm", yes: true }, word).text).toBe("<yes>");
    expect(said(text, { type: "text", text: " hi " }, word).text).toBe("hi");
    expect(said(text, { type: "skipped" }, word)).toEqual({ kind: "skipped", text: "<skipped>" });
    expect(said(text, { type: "delegated" }, word).kind).toBe("delegated");
  });
});

describe("the keyboard", () => {
  it("keeps out of the fields where keys are letters", () => {
    const make = (html: string) => {
      const div = document.createElement("div");
      div.innerHTML = html;
      return div.firstElementChild;
    };
    expect(typing(make('<input type="text">'))).toBe(true);
    expect(typing(make('<input type="number">'))).toBe(true);
    expect(typing(make("<textarea></textarea>"))).toBe(true);
    expect(typing(make('<input type="checkbox">'))).toBe(false);
    expect(typing(make('<input type="radio">'))).toBe(false);
    expect(typing(make("<button></button>"))).toBe(false);
    expect(typing(null)).toBe(false);
  });
});
