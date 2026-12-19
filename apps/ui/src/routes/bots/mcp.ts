// The MCP servers a bot may use, as the editor of a bot offers them.
import type { McpStateName } from "../../lib/rpc/mcp";

export interface McpChoice {
  name: string;
  /** `null`: the bot names a server that `config.toml` no longer declares. */
  state: McpStateName | null;
}

/**
 * Every declared server, in the order of the list, then the ones the bot names
 * that are not declared: they stay in view so that they can be taken away.
 */
export function mcpChoices(
  servers: readonly { name: string; state: McpStateName }[],
  chosen: readonly string[],
): McpChoice[] {
  const declared = new Set(servers.map((s) => s.name));
  return [
    ...servers.map((s) => ({ name: s.name, state: s.state })),
    ...chosen.filter((name) => !declared.has(name)).map((name) => ({ name, state: null })),
  ];
}

/** `chosen` with `name` in or out, once. */
export function toggleServer(chosen: readonly string[], name: string, on: boolean): string[] {
  const rest = chosen.filter((n) => n !== name);
  return on ? [...rest, name] : rest;
}

/** The state of a server heard from the notification; the others are kept. */
export function withState<T extends { name: string; state: McpStateName }>(
  servers: readonly T[],
  news: { name: string; state: McpStateName },
): T[] {
  if (news.state === "deleted") return servers.filter((s) => s.name !== news.name);
  return servers.map((s) => (s.name === news.name ? { ...s, state: news.state } : s));
}
