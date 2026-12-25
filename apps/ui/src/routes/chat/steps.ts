// The blocks of a turn as the thread lays them out: the intermediate steps that
// follow each other (reflections, tools, lessons) go under one folded line; what
// is said, asked or shown to the human stays in the open. Pure: nothing stored.
import type { Block, ToolBlock } from "../../lib/stores/transcript";
import { parts } from "../permissions/input";
import { GOAL_DONE } from "./goals";
import { ASK } from "./questions";
import { sentFile, shownImage } from "./shown";
import { baseName } from "./toolkit";
import { describe, status } from "./tools";

/** Where a block goes: in the group, in the open, or nowhere. */
export type Place = "step" | "shown" | "hidden";

export type Segment =
  /** `key`: the index of its first block, stable while the turn grows. */
  | { kind: "group"; key: number; indexes: number[] }
  | { kind: "block"; key: number; index: number };

/**
 * `card`: the call is drawn as a card of the thread (plan, report, questions,
 * artifact), which the maps of the thread know by call id.
 */
export function placeOf(block: Block, running: boolean, card: (block: ToolBlock) => boolean): Place {
  if (block.kind === "reasoning" || block.kind === "learned") return "step";
  if (block.kind !== "tool") return "shown";
  if (card(block)) return "shown";
  if (block.name === GOAL_DONE && !block.result?.isError) return "hidden";
  if (block.name === ASK && !block.result) return "hidden";
  if (shownImage(block) || sentFile(block)) return "shown";
  // A call to another bot is an exchange of its own.
  if (block.delegated) return "shown";
  const progress = status(block, running);
  // Work in the background goes on after its step: its line stays in sight.
  if (progress === "background") return "shown";
  return progress === "waiting" || progress === "failed" || progress === "refused" ? "shown" : "step";
}

/** The order of the turn is kept: a group is a run of steps, never a gathering. */
export function segments(places: Place[]): Segment[] {
  const out: Segment[] = [];
  let group: number[] | null = null;
  places.forEach((place, index) => {
    if (place === "hidden") return;
    if (place === "shown") {
      group = null;
      out.push({ kind: "block", key: index, index });
    } else if (group) group.push(index);
    else {
      group = [index];
      out.push({ kind: "group", key: index, indexes: group });
    }
  });
  return out;
}

/** A file a turn wrote or edited, with what it added and removed. */
export interface Change {
  path: string;
  added: number;
  removed: number;
}

/** The files the successful `write` and `edit` calls of these blocks changed, each once. */
export function changes(blocks: Block[]): Change[] {
  const found = new Map<string, Change>();
  for (const block of blocks) {
    if (block.kind !== "tool" || block.result?.isError !== false) continue;
    const base = baseName(block.name);
    if (base !== "write" && base !== "edit") continue;
    const path = describe(block.name, block.args).target;
    if (!path) continue;
    const change = found.get(path) ?? { path, added: 0, removed: 0 };
    for (const part of parts(block.name, block.args)) {
      if (part.kind !== "diff") continue;
      change.added += part.lines.filter((l) => l.sign === "+").length;
      change.removed += part.lines.filter((l) => l.sign === "-").length;
    }
    found.set(path, change);
  }
  return [...found.values()];
}
