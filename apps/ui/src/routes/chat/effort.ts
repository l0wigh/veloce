// The levels of thinking, as the gauge of five lights shows them.
import type { Effort } from "../../lib/proto/Effort";

/** The levels the server knows, from the least to the most. */
export const EFFORTS: readonly Effort[] = ["off", "low", "medium", "high", "max"];

const LIGHTS: Record<Effort, number> = { off: 0, low: 1, medium: 3, high: 4, max: 5 };

/** Lights of the gauge (0 to 5) for a level. `undefined`: none chosen. */
export function lights(effort: Effort | undefined): number | undefined {
  return effort ? LIGHTS[effort] : undefined;
}
