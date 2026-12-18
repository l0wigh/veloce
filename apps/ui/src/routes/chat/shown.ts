// What a `show_image` call leaves in the history: a line of text for the model,
// which also carries the id of the stored copy. Nothing else is kept.
import type { ToolBlock } from "../../lib/stores/transcript";

export interface Shown {
  id: string;
  name: string;
  caption?: string;
}

const RESULT = /^Shown to the user: (.*) \(image ([0-9a-f]{64})\)$/s;

/** The image to draw in place of the call; `null` while it runs, or if it failed. */
export function shownImage(block: ToolBlock): Shown | null {
  if (block.name !== "show_image" || !block.result || block.result.isError) return null;
  const found = RESULT.exec(block.result.content.trim());
  if (!found) return null;
  const args = block.args;
  const caption =
    args && typeof args === "object" && !Array.isArray(args) && typeof args.caption === "string"
      ? args.caption.trim()
      : "";
  return { name: found[1], id: found[2], caption: caption || undefined };
}
