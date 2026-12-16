import { describe, expect, it } from "vitest";
import { identity } from "../avatar/identity";
import { match } from "./match";

describe("match", () => {
  it("reads the parts of a path", () => {
    expect(match("/c/:id", "/c/4")).toEqual({ id: "4" });
    expect(match("/", "/")).toEqual({});
    expect(match("/bots", "/bots/a")).toBeNull();
    expect(match("/bots/:name", "/bots/%")).toBeNull();
  });
});

describe("avatar identity", () => {
  it("is stable for a name", () => {
    expect(identity("coder")).toEqual(identity("coder"));
    const looks = new Set(["coder", "ops", "reviewer", "scout"].map((n) => JSON.stringify(identity(n))));
    expect(looks.size).toBeGreaterThan(1);
  });
});
