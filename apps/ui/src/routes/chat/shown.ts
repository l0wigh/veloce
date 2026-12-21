// What a `show_image` call leaves in the history: a line of text for the model,
// which also carries the id of the stored copy. Nothing else is kept.
import type { Block, Item, ToolBlock } from "../../lib/stores/transcript";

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

const SENT = /^Sent to the user: (.*) \(file ([0-9a-f]{64})\)$/s;

/** The file to offer in place of a `send_file` call; `null` while it runs, or if it failed. */
export function sentFile(block: ToolBlock): Shown | null {
  if (block.name !== "send_file" || !block.result || block.result.isError) return null;
  const found = SENT.exec(block.result.content.trim());
  if (!found) return null;
  const args = block.args;
  const caption =
    args && typeof args === "object" && !Array.isArray(args) && typeof args.caption === "string"
      ? args.caption.trim()
      : "";
  return { name: found[1], id: found[2], caption: caption || undefined };
}

export interface Artifact {
  id: string;
  name: string;
  /** 1 for the first `show_html` of this name in the conversation. */
  version: number;
  /** The version of the latest call of the same name. */
  latest: number;
}

const ARTIFACT = /^Shown to the user: (.*) \(artifact ([0-9a-f]{64})\)$/s;

function artifactOf(block: Block): { id: string; name: string } | null {
  if (block.kind !== "tool" || block.name !== "show_html" || !block.result || block.result.isError) return null;
  const found = ARTIFACT.exec(block.result.content.trim());
  return found ? { name: found[1], id: found[2] } : null;
}

/**
 * The artifacts of the thread, by call id, with their version: how many
 * successful `show_html` of the same name came up to it, in the order of the
 * thread. Nothing is kept by the server.
 */
export function artifacts(items: Item[]): Map<string, Artifact> {
  const out = new Map<string, Artifact>();
  const counts = new Map<string, number>();
  for (const item of items) {
    if (item.kind !== "turn") continue;
    for (const block of item.blocks) {
      const found = artifactOf(block);
      if (!found || block.kind !== "tool") continue;
      const version = (counts.get(found.name) ?? 0) + 1;
      counts.set(found.name, version);
      out.set(block.callId, { ...found, version, latest: version });
    }
  }
  for (const artifact of out.values()) artifact.latest = counts.get(artifact.name) ?? artifact.version;
  return out;
}
