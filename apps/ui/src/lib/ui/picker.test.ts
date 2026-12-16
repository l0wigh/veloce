import { describe, expect, it } from "vitest";
import { filterGroups, step } from "./picker";

const groups = [
  { options: [{ value: "", label: "Modèle du bot" }] },
  { label: "anthropic", options: [{ value: "a", label: "claude-opus" }] },
  {
    label: "openai",
    options: [
      { value: "b", label: "gpt-mini" },
      { value: "c", label: "gpt-large" },
    ],
  },
];
const values = (query: string) =>
  filterGroups(groups, query).flatMap((g) => g.options.map((o) => o.value));

describe("picker", () => {
  it("searches names and groups, whatever the case and accents", () => {
    expect(values("  ")).toEqual(["", "a", "b", "c"]);
    expect(values("OPUS")).toEqual(["a"]);
    expect(values("modele")).toEqual([""]);
    expect(values("openai large")).toEqual(["c"]);
    expect(filterGroups(groups, "nothing")).toEqual([]);
  });

  it("moves in the list without leaving it", () => {
    expect(step("ArrowDown", 0, 3)).toBe(1);
    expect(step("ArrowDown", 2, 3)).toBe(2);
    expect(step("ArrowUp", 0, 3)).toBe(0);
    expect(step("Home", 2, 3)).toBe(0);
    expect(step("End", 0, 3)).toBe(2);
    expect(step("a", 0, 3)).toBeNull();
    expect(step("ArrowDown", 0, 0)).toBeNull();
  });
});
