import { describe, expect, it } from "vitest";
import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
import { defaultModel, keyState, keyVariable, money, sortProviders, toName } from "./helpers";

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
