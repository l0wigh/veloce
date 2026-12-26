import { describe, expect, it } from "vitest";
import type { BotSpec } from "../../lib/proto/BotSpec";
import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
import { blankSpec, defaultProvider, isCount, nameProblem, needsKey, toForm, toSpec } from "./form";

const full: BotSpec = {
  name: "dev",
  provider: "anthropic",
  model: "m",
  persona: "shared",
  max_tokens: 100,
  tools: ["read", "future_tool"],
  policy: "auto",
  can_create_bots: true,
  parent: "lead",
  context_window: 5000,
  light_model: "small",
  reflect_every: 0,
  judge_model: "judge",
  reasoning: "high",
};

describe("bot form", () => {
  it("keeps every field of an untouched bot, and the unknown ones", () => {
    const spec = { ...full, later: true } as BotSpec;
    expect(toSpec(toForm(spec), spec)).toEqual(spec);
  });

  it("keeps the voice chosen, and the general one is no voice", () => {
    const spoken = { ...full, voice: "jean" };
    expect(toForm(spoken).voice).toBe("jean");
    expect(toSpec(toForm(spoken), spoken).voice).toBe("jean");
    expect("voice" in toSpec({ ...toForm(spoken), voice: "" }, spoken)).toBe(false);
  });

  it("trims the role, and an empty one is no role", () => {
    expect(toSpec({ ...toForm(full), role: " Lead Dev " }, full).role).toBe("Lead Dev");
    const had = { ...full, role: "Cook" };
    expect(toForm(had).role).toBe("Cook");
    expect("role" in toSpec({ ...toForm(had), role: "  " }, had)).toBe(false);
  });

  it("drops the thinking level once back to automatic", () => {
    const spec = toSpec({ ...toForm(full), reasoning: undefined }, full);
    expect("reasoning" in JSON.parse(JSON.stringify(spec))).toBe(false);
  });

  it("reads empty advanced fields as the defaults", () => {
    const form = { ...toForm(full), maxTokens: " ", lightModel: "", reflectEvery: "" };
    expect(toSpec(form, full)).toMatchObject({
      max_tokens: null,
      light_model: null,
      reflect_every: null,
    });
  });

  it("starts a new bot with safe defaults", () => {
    expect(blankSpec()).toMatchObject({ policy: "smart", can_create_bots: false });
    expect(blankSpec().tools).toContain("ask");
    expect(blankSpec().tools).toContain("subagent");
  });

  it("checks numbers and names", () => {
    expect([isCount(""), isCount("0", 0), isCount("12")]).toEqual([true, true, true]);
    expect([isCount("0"), isCount("-1"), isCount("1.5"), isCount("9999999999")]).toEqual([
      false, false, false, false,
    ]);
    expect(nameProblem(" ", [])).toBe("empty");
    expect(nameProblem("é b", [])).toBe("characters");
    expect(nameProblem("new", [])).toBe("reserved");
    expect(nameProblem("dev", ["dev"])).toBe("taken");
    expect(nameProblem("dev_2-b", ["dev"])).toBeNull();
  });

  it("offers a provider that already works", () => {
    const p = (name: string, key_env: string | null, has_key: boolean): ProviderInfo => ({
      name, kind: "openai", builtin: true, base_url: null, key_env, has_key,
    });
    const list = [p("anthropic", "A", false), p("ollama", null, false), p("openai", "O", true)];
    expect(defaultProvider(list)).toBe("openai");
    expect(defaultProvider(list.slice(0, 2))).toBe("anthropic");
    expect(list.map(needsKey)).toEqual([true, false, false]);
  });
});
