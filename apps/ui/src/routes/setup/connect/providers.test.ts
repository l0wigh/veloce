import { describe, expect, it } from "vitest";
import type { ProviderInfo } from "../../../lib/proto/ProviderInfo";
import type { ProviderStatus } from "../../../lib/proto/ProviderStatus";
import { costOf, families, keyPage, stateOf, title } from "./providers";

const info = (name: string, over: Partial<ProviderInfo> = {}): ProviderInfo => ({
  name,
  kind: "openai",
  builtin: true,
  base_url: null,
  key_env: "X_API_KEY",
  has_key: false,
  ...over,
});
const status = (name: string, over: Partial<ProviderStatus> = {}): ProviderStatus => ({
  name,
  kind: "claude-code",
  state: "not_connected",
  program: null,
  installed: true,
  version: null,
  key_env: null,
  installing: false,
  sign_in: true,
  detail: null,
  bots: [],
  ...over,
});

const claude = info("claude-code", { kind: "claude-code", key_env: null });
const vibe = info("mistral-vibe", { kind: "mistral-vibe", key_env: null });
const ollama = info("ollama", { key_env: null });
const all = [
  info("opencode"),
  info("openrouter"),
  info("mine", { builtin: false, key_env: null }),
  vibe,
  ollama,
  info("anthropic"),
  info("mistral"),
  info("trial", { kind: "mock" }),
  claude,
  info("openai"),
  info("work", { kind: "claude-code", builtin: false, key_env: null }),
];
const names = (list: ProviderInfo[]) => list.map((p) => p.name);

describe("the families", () => {
  it("sorts by kind for subscriptions, leaves out the mock and a silent local one", () => {
    const found = families(all, [], []);
    expect(names(found.subscription)).toEqual(["claude-code", "work", "mistral-vibe"]);
    expect(names(found.api)).toEqual(["anthropic", "openai", "openrouter"]);
    expect(found.local).toEqual([]);
    expect(names(found.others)).toEqual(["mistral", "opencode", "mine"]);
  });
  it("shows the local ones only when the server finds them with a model", () => {
    const found = families(all, [], [{ provider: "ollama", models: ["m"] }]);
    expect(names(found.local)).toEqual(["ollama"]);
    expect(families(all, [], [{ provider: "ollama", models: [] }]).local).toEqual([]);
  });
  it("hides a Claude subscription the interface cannot connect, unless it is", () => {
    const off = status("claude-code", { sign_in: false });
    expect(names(families([claude], [off], []).subscription)).toEqual([]);
    const on = { ...off, state: "connected" as const };
    expect(names(families([claude], [on], []).subscription)).toEqual(["claude-code"]);
  });
});

describe("a card", () => {
  it("says only what is known", () => {
    expect(stateOf(claude, undefined, false)).toBeNull();
    expect(stateOf(claude, status("claude-code", { state: "program_missing" }), false)).toBe(
      "program_missing",
    );
    expect(stateOf(claude, status("claude-code", { installing: true }), false)).toBe("installing");
    expect(stateOf(info("openai"), undefined, false)).toBe("to_connect");
    expect(stateOf(info("openai", { has_key: true }), undefined, false)).toBe("connected");
    expect(stateOf(ollama, undefined, true)).toBe("detected");
  });
  it("names the program of a subscription after its maker and gives the cost", () => {
    expect([title(claude), title(vibe)]).toEqual(["Claude", "Mistral"]);
    expect(costOf(claude, false)).toBe("subscription");
    expect(costOf(info("openai"), false)).toBe("usage");
    expect(costOf(info("mine", { builtin: false }), false)).toBe("service");
    expect(keyPage(info("openai", { builtin: false }))).toBeUndefined();
  });
});
