import { expect, it } from "vitest";
import { EFFORTS, lights } from "./effort";

it("lights one more diode for each level, none for a missing one", () => {
  expect(EFFORTS.map(lights)).toEqual([0, 1, 2, 3, 4]);
  expect(lights(undefined)).toBeUndefined();
});
