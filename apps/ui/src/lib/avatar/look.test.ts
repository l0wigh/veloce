import { describe, expect, it } from "vitest";
import { blankSpec, toForm, toSpec } from "../../routes/bots/form";
import { defaultLook, moodOf, paths, sameLook, SILHOUETTES, withCell } from "./look";

describe("companion drawing", () => {
  it("draws one square of one unit per cell", () => {
    const look = { ...defaultLook("a"), grid: ["1.2.........", ...Array(11).fill("............")] };
    const d = paths(look);
    expect(d["1"]).toBe("M0 0h1v1h-1z");
    expect(d["2"]).toBe("M2 0h1v1h-1z");
    expect(d["3"]).toBe("");
  });

  it("sets one cell and keeps 12 rows of 12", () => {
    const grid = withCell(SILHOUETTES[0].rows, 0, 0, "3");
    expect(grid).toHaveLength(12);
    expect(grid[0]).toBe("3...........");
    expect(grid.every((r) => r.length === 12)).toBe(true);
    expect(withCell([], 11, 11, "1")[11]).toBe("...........1");
  });

  it("gives the same companion to the same name, and a valid one", () => {
    const a = defaultLook("atlas");
    expect(sameLook(a, defaultLook("atlas"))).toBe(true);
    expect(a.body).toMatch(/^#[0-9A-F]{6}$/);
    expect(a.grid.every((r) => /^[.123]{12}$/.test(r))).toBe(true);
  });

  it("reduces six states to four moods", () => {
    expect(["idle", "done", "stream", "tool", "permission", "error"].map((s) => moodOf(s as never))).toEqual([
      "rest", "rest", "work", "work", "wait", "error",
    ]);
  });
});

describe("appearance in the bot form", () => {
  it("is sent when drawn and left out after a reset", () => {
    const base = { ...blankSpec(), name: "a", provider: "p", model: "m", appearance: defaultLook("a") };
    const form = toForm(base);
    expect(toSpec(form, base).appearance).toEqual(base.appearance);
    form.appearance = undefined;
    expect("appearance" in toSpec(form, base)).toBe(false);
    expect("appearance" in toSpec(toForm(blankSpec()), blankSpec())).toBe(false);
  });
});
