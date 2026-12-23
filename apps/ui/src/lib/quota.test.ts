import { describe, expect, it } from "vitest";
import { finitePercent, quotaCells, quotaTone } from "./quota";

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
