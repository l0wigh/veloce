// What a bot learned, as the card shows it. Older events only carry `summary`
// written as "<tool> <subject> (<result>)".

export type Kind = "memory" | "skill" | "upgrade";

export interface Learned {
  kind: Kind;
  subject: string;
  result: string;
}

const SNAKE = /^[a-z]+(?:_[a-z]+)+$/;

/** The category of a tool: memory_save, skill_write, anything else is an improvement. */
export function kindOf(tool: string): Kind {
  return tool === "memory_save" ? "memory" : tool === "skill_write" ? "skill" : "upgrade";
}

/** Structured fields when there are, else the old summary read apart. */
export function readLearned(b: { summary: string; tool?: string; subject?: string; result?: string }): Learned {
  if (b.tool) return { kind: kindOf(b.tool), subject: b.subject ?? "", result: b.result ?? "" };
  const [first = "", ...rest] = b.summary.split(" ");
  if (!SNAKE.test(first)) return { kind: "upgrade", subject: b.summary, result: "" };
  let body = rest.join(" ");
  let result = "";
  const m = /^(.*) \(([^()]*)\)$/s.exec(body);
  if (m) [, body, result] = m;
  return { kind: kindOf(first), subject: body, result };
}

