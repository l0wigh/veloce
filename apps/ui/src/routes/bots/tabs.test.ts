import { describe, expect, it } from "vitest";
import { blankSpec, toForm, type Form } from "./form";
import { countByTab, problems, TAB_OF, TABS, tabForKey, tabToFix } from "./tabs";

const good: Form = { ...toForm(blankSpec()), name: "chef", provider: "p", model: "m" };
const creating = { editing: false, names: ["atlas"], tried: true };
const fields = (form: Form, how = creating) => problems(form, how).map((p) => p.field);

describe("tabs of the bot editor", () => {
  it("gives a tab to every field, and fields to every tab", () => {
    expect(Object.keys(TAB_OF).sort()).toEqual(Object.keys(toForm(blankSpec())).sort());
    expect(new Set(Object.values(TAB_OF))).toEqual(new Set(TABS));
  });

  it("puts each field where a person looks for it", () => {
    const of = (tab: string) => Object.entries(TAB_OF).filter(([, t]) => t === tab).map(([f]) => f);
    expect(of("identity")).toEqual(["name", "role", "voice", "persona", "appearance"]);
    expect(of("ai")).toEqual(["provider", "model", "reasoning"]);
    expect(of("rights")).toEqual(["tools", "mcp"]);
    expect(of("caution")).toContain("policy");
  });

  it("finds nothing to correct in a good form", () => {
    expect(problems(good, creating)).toEqual([]);
  });

  it("says what is empty only after a try, and what is wrong at once", () => {
    const form = { ...good, name: "", model: " ", maxTokens: "many" };
    expect(fields(form, { ...creating, tried: false })).toEqual(["maxTokens"]);
    expect(fields(form)).toEqual(["name", "model", "maxTokens"]);
    expect(fields({ ...good, name: "atlas" }, { ...creating, tried: false })).toEqual(["name"]);
  });

  it("does not check the name of an existing bot", () => {
    expect(fields({ ...good, name: "atlas" }, { ...creating, editing: true })).toEqual([]);
  });

  it("accepts 0 for the messages between two reviews only", () => {
    expect(fields({ ...good, reflectEvery: "0", contextWindow: "0" })).toEqual(["contextWindow"]);
  });

  it("leads to the tab of the error, staying on one that has some", () => {
    const list = problems({ ...good, model: "", maxTokens: "x", reflectEvery: "-1" }, creating);
    expect(countByTab(list)).toEqual({ identity: 0, ai: 1, rights: 0, caution: 2 });
    expect(tabToFix(list, "identity")).toBe("ai");
    expect(tabToFix(list, "caution")).toBe("caution");
    expect(tabToFix([], "rights")).toBe("rights");
  });

  it("moves with the arrows, going round, and with Home and End", () => {
    expect(tabForKey("ArrowRight", "identity")).toBe("ai");
    expect(tabForKey("ArrowRight", "caution")).toBe("identity");
    expect(tabForKey("ArrowLeft", "identity")).toBe("caution");
    expect(tabForKey("Home", "rights")).toBe("identity");
    expect(tabForKey("End", "ai")).toBe("caution");
    expect(tabForKey("a", "ai")).toBeNull();
  });
});
