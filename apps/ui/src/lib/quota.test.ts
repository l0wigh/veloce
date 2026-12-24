import { describe, expect, it } from "vitest";
import type { QuotaStatus } from "./proto/QuotaStatus";
import { conversationProvider, finitePercent, highestUse, mostUsed, quotaCells, quotaTone } from "./quota";

describe("quota presentation", () => {
  it("uses the exact green, amber and red thresholds", () => {
    for (const value of [0, 12.5, 69.999]) expect(quotaTone(value)).toBe("ok");
    for (const value of [70, 75, 89.999]) expect(quotaTone(value)).toBe("warn");
    for (const value of [90, 99, 100]) expect(quotaTone(value)).toBe("danger");
  });

  it("keeps missing and non-finite readings unavailable, never zero", () => {
    for (const value of [null, undefined, Number.NaN, Number.POSITIVE_INFINITY, Number.NEGATIVE_INFINITY]) {
      expect(finitePercent(value)).toBeNull();
      expect(quotaTone(value)).toBe("unavailable");
      expect(quotaCells(value)).toBeNull();
    }
  });

  it("uses the highest finite reading for the global tone", () => {
    expect(quotaTone(Math.max(...[12, Number.NaN, 70].filter(Number.isFinite)))).toBe("warn");
    expect(quotaTone(Math.max(...[12, 90].filter(Number.isFinite)))).toBe("danger");
    expect(quotaTone(null)).toBe("unavailable");
  });

  it("fills cells from a real reading, including a real zero", () => {
    expect(quotaCells(0)).toBe(0);
    expect(quotaCells(0.1)).toBe(1);
    expect(quotaCells(50)).toBe(10);
    expect(quotaCells(100)).toBe(20);
    expect(quotaCells(140)).toBe(20);
    expect(quotaCells(-10)).toBe(0);
  });
});

describe("the provider that the gauge shows", () => {
  const status = (provider: string, ...used: number[]): QuotaStatus => ({
    provider,
    kind: "claude_code",
    windows: used.map((used_percent) => ({ kind: "weekly", used_percent })),
  });

  it("is the one chosen for the conversation, else the bot's", () => {
    const bots = { athena: "claude-code" };
    expect(conversationProvider({ bot: "athena" }, bots)).toBe("claude-code");
    const chosen = { bot: "athena", provider: "opencode-go", model: "m" };
    expect(conversationProvider(chosen, bots)).toBe("opencode-go");
    expect(conversationProvider({ bot: "gone" }, bots)).toBeUndefined();
  });

  it("is the most used one outside a conversation", () => {
    expect(mostUsed([])).toBeUndefined();
    expect(mostUsed([status("a"), status("b", 0)])?.provider).toBe("b");
    expect(mostUsed([status("a", 10, 30), status("b", 20)])?.provider).toBe("a");
    expect(mostUsed([status("a")])?.provider).toBe("a");
  });

  it("never reads a missing or non-finite value as zero", () => {
    expect(highestUse(status("a"))).toBeNull();
    expect(highestUse(status("a", Number.NaN, Number.POSITIVE_INFINITY))).toBeNull();
    expect(highestUse(status("a", Number.NaN, 0))).toBe(0);
  });
});
