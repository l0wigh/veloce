import { expect, test } from "vitest";
import { jumped } from "./scroll";

test("a prompt that shrinks is not a jump, a screen or more is", () => {
  const box = (scrollTop: number) => ({ scrollTop, scrollHeight: 4000, clientHeight: 700 });
  expect(jumped(3300, box(3200))).toBe(false);
  expect(jumped(3300, box(3301))).toBe(false);
  expect(jumped(3300, box(2600))).toBe(true);
  expect(jumped(3300, box(0))).toBe(true);
});
