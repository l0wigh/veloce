import { expect, it } from "vitest";
import { EFFORTS, lights } from "./effort";

it("lights 0, 1, 2, 4 and 5 diodes, none for the automatic level", () => {
  expect(EFFORTS.map(lights)).toEqual([0, 1, 2, 4, 5]);
  expect(lights(undefined)).toBeUndefined();
});
