import { describe, expect, it } from "vitest";
import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
import { allowanceNotice, defaultModel, isSubscription, keepLines, keyState, stateTone, keyVariable, money, sortProviders, toName, parseAmount, parseRoomCaps, parseSteps, usageGroupLabel } from "./helpers";

const provider = (name: string, more: Partial<ProviderInfo> = {}): ProviderInfo => ({
  name,
  kind: "openai",
  builtin: true,
  base_url: null,
  key_env: null,
  has_key: false,
  ...more,
});

describe("settings helpers", () => {
  it("lists the known providers first and hides the trial one", () => {
    const list = [
      provider("zzz"),
      provider("ollama"),
      provider("mock", { kind: "mock" }),
      provider("anthropic"),
    ];
    expect(sortProviders(list).map((p) => p.name)).toEqual(["anthropic", "ollama", "zzz"]);
  });

  it("tells whether a key is needed", () => {
    expect(keyState(provider("a", { key_env: "K" }))).toBe("missing");
    expect(keyState(provider("a", { key_env: "K", has_key: true }))).toBe("saved");
    expect(keyState(provider("ollama"))).toBe("none");
    expect(keyState(provider("claude-code", { kind: "claude-code" }))).toBe("subscription");
  });

  it("preselects a model", () => {
    expect(defaultModel("anthropic", ["a", "claude-sonnet-5-5"])).toBe("claude-sonnet-5-5");
    expect(defaultModel("ollama", ["llama", "qwen3:8b"])).toBe("qwen3:8b");
    expect(defaultModel("gemini", ["g1", "g2"])).toBe("g1");
    expect(defaultModel("openai", [])).toBe("gpt-6.1-sol");
    expect(defaultModel("mine", [])).toBe("");
  });

  it("makes valid names", () => {
    expect(toName(" Mon aide à moi! ")).toBe("Mon-aide-a-moi");
    expect(keyVariable("my-llm")).toBe("MY_LLM_API_KEY");
    expect(keyVariable("1st")).toBe("_1ST_API_KEY");
  });

  it("shows small costs with more decimals", () => {
    expect(money(0.0042, "en")).toBe("$0.0042");
    expect(money(12.345, "en")).toBe("$12.35");
  });
});

it("a limit is empty, an amount, or refused", () => {
  expect(parseAmount("  ")).toBeNull();
  expect(parseAmount("0")).toBe(0);
  expect(parseAmount("0,5")).toBe(0.5);
  expect(parseAmount(".25")).toBe(0.25);
  for (const refused of ["-1", "NaN", "Infinity", "1e999", "1e13", "0x10", "$2", "1.2.3"]) {
    expect(parseAmount(refused), refused).toBeUndefined();
  }
});

it("reads the tool steps of a turn", () => {
  expect(parseSteps(" 200 ")).toBe(200);
  expect(parseSteps("1")).toBe(1);
  expect(parseSteps("1000")).toBe(1000);
  for (const refused of ["", "0", "1001", "2.5", "-3", "1e2", "ten"]) {
    expect(parseSteps(refused)).toBeUndefined();
  }
});

describe("provider status", () => {
  it("colors the state of a provider", () => {
    expect(stateTone("connected")).toBe("ok");
    expect(stateTone("not_connected")).toBe("neutral");
    expect(stateTone("program_missing")).toBe("danger");
    expect(stateTone("broken")).toBe("danger");
  });

  it("keeps the last lines of an installation", () => {
    expect(keepLines(["a"], "b")).toEqual(["a", "b"]);
    expect(keepLines(["a", "b", "c"], "d", 3)).toEqual(["b", "c", "d"]);
  });
});

describe("Mistral Vibe", () => {
  it("is offered after the Mistral API, as a subscription with its own default model", () => {
    const list = [
      provider("opencode"),
      provider("mistral-vibe", { kind: "mistral-vibe" }),
      provider("mistral"),
      provider("claude-code", { kind: "claude-code" }),
    ];
    expect(sortProviders(list).map((p) => p.name)).toEqual(["claude-code", "mistral", "mistral-vibe", "opencode"]);
    expect(keyState(list[1])).toBe("subscription");
    expect(isSubscription("claude-code")).toBe(true);
    expect(isSubscription("openai")).toBe(false);
    expect(defaultModel("mistral-vibe", [])).toBe("mistral-5-0-flash");
    expect(defaultModel("mistral-vibe", ["mistral-large-4-0", "mistral-5-0-flash"])).toBe("mistral-5-0-flash");
  });

  it("warns about the bill with pay-as-you-go, and about the pause when it is used up", () => {
    const a = (used_percent: number, pay_as_you_go = false) => ({ used_percent, resets: null, pay_as_you_go });
    expect(allowanceNotice(a(12))).toBeNull();
    expect(allowanceNotice(a(99))).toBeNull();
    expect(allowanceNotice(a(100))).toBe("empty");
    expect(allowanceNotice(a(130))).toBe("empty");
    // Billed past 100 %: not paused.
    expect(allowanceNotice(a(100, true))).toBe("billed");
    expect(allowanceNotice(a(5, true))).toBe("billed");
  });
});

it("labels the usage groups, with a word for what no call has", () => {
  const group = { bot: "atlas", model: "m", room: null, caller: "orion" };
  expect(usageGroupLabel(group, "bot_model", "(none)")).toBe("atlas m");
  expect(usageGroupLabel(group, "room", "(none)")).toBe("(none)");
  expect(usageGroupLabel(group, "caller", "(none)")).toBe("orion");
});

it("reads the ceiling of each room", () => {
  expect(parseRoomCaps([])).toBeNull();
  expect(parseRoomCaps([{ name: "kitchen", amount: "2.5" }])).toEqual({ kitchen: 2.5 });
  expect(parseRoomCaps([{ name: " kitchen ", amount: "0,5" }])).toEqual({ kitchen: 0.5 });
  for (const refused of [
    [{ name: "", amount: "1" }],
    [{ name: "kitchen", amount: "" }],
    [{ name: "kitchen", amount: "-1" }],
    [
      { name: "kitchen", amount: "1" },
      { name: "", amount: "2" },
    ],
  ]) {
    expect(parseRoomCaps(refused), JSON.stringify(refused)).toBeUndefined();
  }
});
