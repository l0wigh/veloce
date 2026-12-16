// The arguments of a tool call, as blocks a person can read. Every argument is
// in one of them.
import type { JsonValue } from "../../lib/proto/serde_json/JsonValue";
import { diffLines, type DiffLine } from "./diff";

export type Part =
  /** `exact`: shown in the order of its characters, whatever their alphabet. */
  | { kind: "text"; label: string; text: string; exact: boolean }
  | { kind: "diff"; label: "change" | "content"; lines: DiffLine[] };

const EXACT = ["command", "path", "url"];

export function parts(name: string, args: JsonValue): Part[] {
  if (args === null) return [];
  if (typeof args !== "object" || Array.isArray(args)) {
    return [{ kind: "text", label: "", text: JSON.stringify(args, null, 2), exact: true }];
  }
  const rest: Record<string, JsonValue | undefined> = { ...args };
  const out: Part[] = [];
  const text = (key: string) => {
    const value = rest[key];
    if (value === undefined) return;
    delete rest[key];
    const string = typeof value === "string" ? value : JSON.stringify(value, null, 2);
    out.push({ kind: "text", label: key, text: string, exact: EXACT.includes(key) });
  };
  text("path");
  text("command");
  if (name === "write" && typeof rest.content === "string") {
    out.push({ kind: "diff", label: "content", lines: diffLines("", rest.content) });
    delete rest.content;
  } else if (name === "edit" && typeof rest.old === "string" && typeof rest.new === "string") {
    out.push({ kind: "diff", label: "change", lines: diffLines(rest.old, rest.new) });
    delete rest.old;
    delete rest.new;
  }
  Object.keys(rest).forEach(text);
  return out;
}

/**
 * A request can arrive without its arguments. `complete`: the summary says the
 * whole action anyway. `refuse`: a file would be changed without its content
 * having been shown, so it cannot be allowed from here.
 */
export function missing(name: string, args: JsonValue): "complete" | "warn" | "refuse" {
  if (args !== null || ["shell", "http_fetch", "read"].includes(name)) return "complete";
  return name === "write" || name === "edit" ? "refuse" : "warn";
}
