// The levels of thinking, as the gauge of five lights shows them.
import type { Effort } from "../../lib/proto/Effort";

/** The levels the server knows, from the least to the most. */
export const EFFORTS: readonly Effort[] = ["off", "low", "medium", "high", "max"];

// As in the mock-up: none, 1, 2, 4 and 5 lights.
const LIGHTS: Record<Effort, number> = { off: 0, low: 1, medium: 2, high: 4, max: 5 };

/** Lights of the gauge (0 to 5) for a level. `undefined`: none chosen, the "Automatic" glyph. */
export function lights(effort: Effort | undefined): number | undefined {
  return effort ? LIGHTS[effort] : undefined;
}
