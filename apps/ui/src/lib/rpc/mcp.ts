// The shapes of the `mcp.*` methods; the server answers with plain JSON.

/** `[mcp.<name>]` of `config.toml`; a secret is only ever the name of a variable. */
export interface McpDeclaration {
  command?: string;
  args?: string[];
  env_from?: string[];
  env?: Record<string, string>;
  cwd?: "project" | "global";
  url?: string;
  bearer_env?: string;
  auth?: "oauth";
  client_id?: string;
  client_secret_env?: string;
  scopes?: string[];
  timeout_s?: number;
  max_output?: number;
  allow_tools?: string[];
  deny_tools?: string[];
}

export type McpStateName =
  | "idle"
  | "starting"
  | "ready"
  | "failed"
  | "not_connected"
  | "reconnect"
  | "deleted";

export interface McpOauth {
  connected: boolean;
  reconnect?: boolean;
  /** Unix time in seconds; absent when the token does not expire. */
  expires_at?: number | null;
  scopes?: string[];
}

/** An entry of `mcp.list` and the parameters of the `mcp.state` notification. */
export interface McpState {
  name: string;
  state: McpStateName;
  tools: number | null;
  tokens: number | null;
  error: string | null;
  oauth: McpOauth | null;
  /** After a sign-in: `connected`, `denied`, `failed` or `signed_out`. */
  result?: string;
}

export interface McpVariable {
  name: string;
  set: boolean;
}

/** `mcp.get`, and the answer of `mcp.save`. */
export interface McpEditable {
  name: string;
  scope: string;
  transport: "stdio" | "http";
  config: McpDeclaration;
  secrets: McpVariable[];
  /** Fingerprint of the table as read; give it back to change the server. */
  revision: string | null;
}

export interface McpBotUse {
  name: string;
  project: boolean;
}

export interface McpServerInfo extends McpEditable, McpState {
  auth: "none" | "bearer" | "oauth";
  /** The command or the address. */
  target: string | null;
  bots: McpBotUse[];
}

export interface McpTool {
  name: string;
  original: string;
  read_only: boolean;
  description: string;
}

export interface McpTestResult {
  ok: boolean;
  server?: { name: string; version: string } | null;
  tools?: McpTool[];
  tokens?: number;
  collisions?: string[];
  error: string | null;
}

export interface McpAuthorize {
  authorize_url: string;
  redirect_uri: string;
  /** The browser may not reach this server: the address it is sent back to is to be pasted. */
  paste: boolean;
}
