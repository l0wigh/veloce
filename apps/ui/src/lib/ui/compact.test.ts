import { describe, expect, it } from "vitest";
import { compaction } from "./compact";

describe("compaction", () => {
  it("shrinks only past 24px", () => {
    expect(compaction(false, 0)).toBe(false);
    expect(compaction(false, 24)).toBe(false);
    expect(compaction(false, 25)).toBe(true);
  });

  it("grows back only under 14px", () => {
    expect(compaction(true, 24)).toBe(true);
    expect(compaction(true, 14)).toBe(true);
    expect(compaction(true, 13)).toBe(false);
    expect(compaction(true, 0)).toBe(false);
  });

  it("does not flicker around the threshold", () => {
    let compact = false;
    for (const top of [30, 20, 26, 18, 22]) compact = compaction(compact, top);
    expect(compact).toBe(true);
  });
});
