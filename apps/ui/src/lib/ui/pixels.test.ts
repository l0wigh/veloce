import { describe, expect, it } from "vitest";
import { crisp } from "./pixels.svelte";

describe("crisp", () => {
  const cellsInDevicePx = (size: number, cells: number, dpr: number) => (crisp(size, cells, dpr) * dpr) / cells;

  it("gives whole device pixels per cell on any screen", () => {
    for (const dpr of [1, 1.25, 1.5, 2, 2.625, 3])
      for (const size of [12, 14, 16, 18, 20, 24, 28, 36])
        expect(Number.isInteger(Math.round(cellsInDevicePx(size, 12, dpr) * 1e6) / 1e6)).toBe(true);
  });

  it("keeps a size that already falls right, grows by a third at most", () => {
    expect(crisp(24, 12, 1)).toBe(24);
    expect(crisp(16, 16, 2)).toBe(16);
    expect(crisp(28, 12, 1)).toBe(24);
    expect(crisp(20, 12, 1)).toBe(24);
    expect(crisp(20, 12, 1, 1)).toBe(12);
    expect(crisp(24, 12, 2.625, 1)).toBeLessThanOrEqual(24);
    expect(crisp(16, 12, 1)).toBe(12);
    for (const dpr of [1, 1.25, 1.5, 2, 2.625, 3]) expect(crisp(16, 16, dpr)).toBeLessThanOrEqual(16 * 1.35);
  });
});
