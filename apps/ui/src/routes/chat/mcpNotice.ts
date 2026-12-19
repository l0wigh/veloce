// The lines the server writes when an MCP server could not be used for a turn
// ("MCP server github unavailable: …"), read back to be said in the language of
// the interface, with a way to Settings. The text is the English of the server
// (`core.mcp.*`): a test reads the locale file and fails if it changes.

export type McpNotice = {
  server: string;
  /** `login` and `reconnect`: Settings is where it is mended. */
  kind: "unavailable" | "login" | "reconnect";
  reason: string;
};

const LINE = /^MCP server ([a-z0-9-]+) unavailable: ([\s\S]*)$/;
export const LOGIN = "not signed in: connect it in Settings";
export const RECONNECT = "the sign-in has expired: reconnect it in Settings";

export function mcpNotice(message: string): McpNotice | null {
  const m = LINE.exec(message);
  if (!m) return null;
  const [, server, reason] = m;
  if (reason === LOGIN) return { server, kind: "login", reason };
  if (reason === RECONNECT) return { server, kind: "reconnect", reason };
  return { server, kind: "unavailable", reason };
}
