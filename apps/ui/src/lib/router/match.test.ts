import { describe, expect, it } from "vitest";
import { CHARACTERS, defaultLook, SILHOUETTES } from "../avatar/look";
import { match } from "./match";

describe("match", () => {
  it("reads the parts of a path", () => {
    expect(match("/c/:id", "/c/4")).toEqual({ id: "4" });
    expect(match("/", "/")).toEqual({});
    expect(match("/bots", "/bots/a")).toBeNull();
    expect(match("/bots/:name", "/bots/%")).toBeNull();
  });
});

describe("default companion", () => {
  it("is stable for a name and valid", () => {
    expect(defaultLook("coder")).toEqual(defaultLook("coder"));
    const looks = new Set(["coder", "ops", "reviewer", "scout", "a", "b"].map((n) => JSON.stringify(defaultLook(n))));
    expect(looks.size).toBeGreaterThan(1);
    for (const s of SILHOUETTES) {
      expect(s.rows).toHaveLength(12);
      for (const row of s.rows) expect(row).toMatch(/^[.123]{12}$/);
    }
    for (const c of CHARACTERS) {
      expect(c.look.grid).toHaveLength(12);
      for (const row of c.look.grid) expect(row).toMatch(/^[.123]{12}$/);
      for (const color of [c.look.body, c.look.accent, c.look.eyes]) expect(color).toMatch(/^#[0-9A-F]{6}$/);
    }
  });
});
