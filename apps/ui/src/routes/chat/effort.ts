// The levels of thinking, as the gauge of five lights shows them.
import type { Effort } from "../../lib/proto/Effort";

/** The levels the server knows, from the least to the most. */
export const EFFORTS: readonly Effort[] = ["off", "low", "medium", "high", "max"];

/** Lights of the gauge (0 to 5): the position of the level. `undefined`: none chosen. */
export function lights(effort: Effort | undefined): number | undefined {
  const at = effort ? EFFORTS.indexOf(effort) : -1;
  return at < 0 ? undefined : at;
}
