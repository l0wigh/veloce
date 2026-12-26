// MCP servers of the settings page: the form that edits a declaration, and
// what the interface says of a state. Nothing here talks to the server or
// draws anything.
import type {
  McpDeclaration,
  McpStateName,
  McpOauth,
  McpState,
  McpVariable,
  McpEditable,
  McpBotUse,
  McpServerInfo,
  McpTool,
  McpTestResult,
  McpAuthorize,
} from "../../lib/rpc/mcp";

// ---------------------------------------------------------------- the form

export type McpAuthKind = "none" | "bearer" | "oauth";

/** A secret variable: its value is typed, and never read back. */
export interface SecretRow {
  name: string;
  value: string;
  /** The server already has a value for it. */
  set: boolean;
}

/** What the fields hold, as text. */
export interface McpForm {
  name: string;
  /** `true` once saved: the name no longer changes. */
  existing: boolean;
  transport: "stdio" | "http";
  command: string;
  /** One per line. */
  args: string;
  /** `KEY=value`, one per line; not secret. */
  env: string;
  /** What the two fields above were made from: text cannot say it all (line breaks, spaces, an empty one). */
  written?: { args: string; env: string; from: Pick<McpDeclaration, "args" | "env"> };
  secrets: SecretRow[];
  cwd: "project" | "global";
  url: string;
  auth: McpAuthKind;
  bearer: SecretRow;
  clientId: string;
  clientSecret: SecretRow;
  scopes: string;
  timeout: string;
  maxOutput: string;
  allow: string;
  deny: string;
}

export const NAME_MAX = 24;
export const TIMEOUT_MAX = 600;
export const OUTPUT_MAX = 100_000;
export const ARGS_MAX = 64;
export const VALUE_MAX = 4096;

const NAME = /^[a-z0-9-]+$/;
const VARIABLE = /^[A-Za-z_][A-Za-z0-9_]*$/;
/** Variables the server refuses to store a value for. */
const RESERVED = ["PATH", "HOME", "SHELL", "EDITOR", "USER"];
const RESERVED_PREFIXES = ["LD_", "DYLD_", "VELOCE_"];

/** A name a server can have: what a person typed, made valid. */
export function toServerName(text: string): string {
  const plain = text
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "");
  return plain.slice(0, NAME_MAX).replace(/-+$/, "");
}

/** The variable proposed for the fixed token of a server. */
export function bearerVariable(name: string): string {
  const base = name.toUpperCase().replace(/[^A-Z0-9]+/g, "_").replace(/^_+|_+$/g, "");
  return `MCP_${base || "SERVER"}_TOKEN`;
}

/** The variable proposed for the client secret of an OAuth server. */
export function clientSecretVariable(name: string): string {
  return bearerVariable(name).replace(/_TOKEN$/, "_CLIENT_SECRET");
}

export function variableAllowed(name: string): boolean {
  return (
    VARIABLE.test(name) &&
    !RESERVED.includes(name) &&
    !RESERVED_PREFIXES.some((p) => name.startsWith(p))
  );
}

const row = (name = "", set = false): SecretRow => ({ name, value: "", set });

export function emptyForm(): McpForm {
  return {
    name: "",
    existing: false,
    transport: "stdio",
    command: "",
    args: "",
    env: "",
    secrets: [],
    cwd: "project",
    url: "",
    auth: "none",
    bearer: row(),
    clientId: "",
    clientSecret: row(),
    scopes: "",
    timeout: "",
    maxOutput: "",
    allow: "",
    deny: "",
  };
}

const lines = (text: string): string[] =>
  text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);

/** Globs and scopes: one per line, or separated by commas or spaces. */
const words = (text: string): string[] => text.split(/[\s,]+/).filter(Boolean);

/** The form of a server read from the server. No value is in it, only whether one is set. */
export function fromServer(server: McpEditable): McpForm {
  const c = server.config;
  const isSet = (name: string | undefined) =>
    !!name && server.secrets.some((s) => s.name === name && s.set);
  const form = emptyForm();
  form.name = server.name;
  form.existing = true;
  form.transport = server.transport;
  form.command = c.command ?? "";
  form.args = (c.args ?? []).join("\n");
  form.env = Object.entries(c.env ?? {})
    .map(([k, v]) => `${k}=${v}`)
    .join("\n");
  form.written = { args: form.args, env: form.env, from: { args: c.args, env: c.env } };
  form.secrets = (c.env_from ?? []).map((n) => row(n, isSet(n)));
  form.cwd = c.cwd ?? "project";
  form.url = c.url ?? "";
  form.auth = c.auth === "oauth" ? "oauth" : c.bearer_env ? "bearer" : "none";
  form.bearer = row(c.bearer_env ?? "", isSet(c.bearer_env));
  form.clientId = c.client_id ?? "";
  form.clientSecret = row(c.client_secret_env ?? "", isSet(c.client_secret_env));
  form.scopes = (c.scopes ?? []).join("\n");
  form.timeout = c.timeout_s ? String(c.timeout_s) : "";
  form.maxOutput = c.max_output ? String(c.max_output) : "";
  form.allow = (c.allow_tools ?? []).join("\n");
  form.deny = (c.deny_tools ?? []).join("\n");
  return form;
}

/** `KEY=value` lines. `undefined` for a line that is not one. */
export function parseEnv(text: string): Record<string, string> | undefined {
  const env: Record<string, string> = {};
  for (const line of lines(text)) {
    const at = line.indexOf("=");
    const key = line.slice(0, Math.max(at, 0)).trim();
    if (at < 1 || !VARIABLE.test(key)) return undefined;
    env[key] = line.slice(at + 1).trim();
  }
  return env;
}

/** The arguments: those of the server as long as the field is as it was. */
const argsOf = ({ args, written }: McpForm): string[] =>
  written?.args === args ? (written.from.args ?? []) : lines(args);

/** Likewise for the variables. */
const envOf = ({ env, written }: McpForm): Record<string, string> | undefined =>
  written?.env === env ? (written.from.env ?? {}) : parseEnv(env);

const whole = (text: string): number | undefined =>
  /^\d{1,9}$/.test(text.trim()) ? Number(text.trim()) : undefined;

export type McpIssue =
  | "name"
  | "name_taken"
  | "command"
  | "args"
  | "env"
  | "secret_name"
  | "secret_twice"
  | "url"
  | "bearer_name"
  | "client_secret_name"
  | "timeout"
  | "max_output"
  | "long";

/** The folding blocks of the form that hold fields. */
export type McpBlock = "connection" | "secrets" | "limits";

/** The block where the field of an issue is: it opens to show it. */
export function issueBlock(issue: McpIssue): McpBlock {
  switch (issue) {
    case "secret_name":
    case "secret_twice":
    case "bearer_name":
    case "client_secret_name":
      return "secrets";
    case "timeout":
    case "max_output":
      return "limits";
    default:
      return "connection";
  }
}

/** The first thing wrong with a form, or `null`. The server checks all again. */
export function validate(form: McpForm, taken: readonly string[] = []): McpIssue | null {
  if (!NAME.test(form.name) || form.name.length > NAME_MAX) return "name";
  if (!form.existing && taken.includes(form.name)) return "name_taken";
  if (form.transport === "stdio") {
    if (!form.command.trim()) return "command";
    const args = argsOf(form);
    if (args.length > ARGS_MAX) return "args";
    if (args.some((a) => a.length > VALUE_MAX) || form.command.length > VALUE_MAX) return "long";
    const env = envOf(form);
    if (!env) return "env";
    if (Object.entries(env).some(([k, v]) => k.length > VALUE_MAX || v.length > VALUE_MAX))
      return "long";
    const names = form.secrets.map((s) => s.name.trim());
    if (names.some((n) => !variableAllowed(n))) return "secret_name";
    if (new Set(names).size !== names.length) return "secret_twice";
  } else {
    const url = form.url.trim();
    if (!/^https?:\/\/[^\s/?#@]+(?:[/?#]\S*)?$/.test(url) || url.length > VALUE_MAX) return "url";
    if (form.auth === "bearer" && !variableAllowed(form.bearer.name.trim())) return "bearer_name";
    if (form.auth === "oauth") {
      const secret = form.clientSecret.name.trim();
      if (secret && !variableAllowed(secret)) return "client_secret_name";
    }
  }
  for (const [text, max, issue] of [
    [form.timeout, TIMEOUT_MAX, "timeout"],
    [form.maxOutput, OUTPUT_MAX, "max_output"],
  ] as const) {
    if (!text.trim()) continue;
    const n = whole(text);
    if (n === undefined || n < 1 || n > max) return issue;
  }
  return null;
}

/** The declaration to send. Empty things are left out, as the server writes them. */
export function toDeclaration(form: McpForm): McpDeclaration {
  const c: McpDeclaration = {};
  if (form.transport === "stdio") {
    c.command = form.command.trim();
    const args = argsOf(form);
    if (args.length) c.args = args;
    const env = envOf(form) ?? {};
    if (Object.keys(env).length) c.env = env;
    const names = form.secrets.map((s) => s.name.trim()).filter(Boolean);
    if (names.length) c.env_from = names;
    if (form.cwd !== "project") c.cwd = form.cwd;
  } else {
    c.url = form.url.trim();
    if (form.auth === "bearer") c.bearer_env = form.bearer.name.trim();
    if (form.auth === "oauth") {
      c.auth = "oauth";
      if (form.clientId.trim()) c.client_id = form.clientId.trim();
      if (form.clientSecret.name.trim()) c.client_secret_env = form.clientSecret.name.trim();
      const scopes = words(form.scopes);
      if (scopes.length) c.scopes = scopes;
    }
  }
  if (form.timeout.trim()) c.timeout_s = Number(form.timeout);
  if (form.maxOutput.trim()) c.max_output = Number(form.maxOutput);
  const allow = words(form.allow);
  if (allow.length) c.allow_tools = allow;
  const deny = words(form.deny);
  if (deny.length) c.deny_tools = deny;
  return c;
}

/** The rows that hold a secret value, according to the transport and the sign-in. */
function secretRows(form: McpForm): SecretRow[] {
  if (form.transport === "stdio") return form.secrets;
  if (form.auth === "bearer") return [form.bearer];
  if (form.auth === "oauth") return [form.clientSecret];
  return [];
}

/**
 * The values typed, by variable. A field left empty sends nothing: the value
 * the server holds stays.
 */
export function secretsOf(form: McpForm): Record<string, string> {
  const out: Record<string, string> = {};
  for (const r of secretRows(form)) {
    const name = r.name.trim();
    if (name && r.value.trim()) out[name] = r.value.trim();
  }
  return out;
}

/** Variables with no value, typed or already on the server. */
export function missingSecrets(form: McpForm): string[] {
  return secretRows(form)
    .filter((r) => r.name.trim() && !r.value.trim() && !r.set)
    .map((r) => r.name.trim());
}

// ----------------------------------------------------------------- states

/** The list after a `mcp.state` notification: a server that is gone leaves it. */
export function applyState(list: McpServerInfo[], news: McpState): McpServerInfo[] {
  if (news.state === "deleted") return list.filter((s) => s.name !== news.name);
  const at = list.findIndex((s) => s.name === news.name);
  // Unknown here: added from another window. The page reloads the list.
  if (at < 0) return list;
  const { result: _result, name: _name, ...state } = news;
  const before = list[at];
  const next = { ...before, ...state };
  // The first `ready` can come before the count of the tools: keep the last one.
  if (news.state === "ready" && !news.tools && before.tools) {
    next.tools = before.tools;
    next.tokens = before.tokens;
  }
  return [...list.slice(0, at), next, ...list.slice(at + 1)];
}

/** Whether the list lacks a server the notification names. */
export function isUnknown(list: McpServerInfo[], news: McpState): boolean {
  return news.state !== "deleted" && !list.some((s) => s.name === news.name);
}

export type StateTone = "ok" | "danger" | "accent" | "neutral";

/** How bad a state is, for the colour of its chip. */
export function stateTone(state: McpStateName): StateTone {
  switch (state) {
    case "ready":
      return "ok";
    case "failed":
      return "danger";
    case "reconnect":
    case "not_connected":
      return "accent";
    default:
      return "neutral";
  }
}

/** The addresses the browser may be sent to for a sign-in: `https`, or this machine. */
export function authorizeUrlAllowed(text: string): boolean {
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return false;
  }
  if (url.username || url.password) return false;
  if (url.protocol === "https:") return true;
  return url.protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
}

/** Whether the server changed since the form was read: its revision is not the one sent. */
export function wasChanged(sent: string | null, current: string | null): boolean {
  return sent !== null && sent !== current;
}

/** The bots of a project among those a deletion would touch. */
export function projectBots(bots: McpBotUse[]): string[] {
  return bots.filter((b) => b.project).map((b) => b.name);
}
