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

/** A memory_save or skill_write call that went through: shown as a card, not a tool line. */
export function learnedCall(b: { name: string; args: unknown; result?: { content: string; isError: boolean } }): Learned | undefined {
  if ((b.name !== "memory_save" && b.name !== "skill_write") || !b.result || b.result.isError) return undefined;
  const args = (b.args ?? {}) as Record<string, unknown>;
  const pick = (k: string) => (typeof args[k] === "string" ? (args[k] as string) : "");
  const subject = b.name === "memory_save" ? pick("text") : pick("name") || pick("description");
  return { kind: kindOf(b.name), subject, result: b.result.content };
}
