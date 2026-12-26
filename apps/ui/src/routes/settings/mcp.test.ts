import { describe, expect, it } from "vitest";
import type { McpEditable, McpServerInfo, McpState } from "../../lib/rpc/mcp";
import {
  applyState, authorizeUrlAllowed, bearerVariable, emptyForm, fromServer, issueBlock, missingSecrets, parseEnv,
  projectBots, secretsOf, stateTone, toDeclaration, toServerName, validate, variableAllowed, wasChanged,
} from "./mcp";

const stdio = () => ({ ...emptyForm(), name: "files", command: "npx" });
const http = () => ({ ...emptyForm(), name: "notion", transport: "http" as const, url: "https://mcp.example.com/mcp" });

describe("the name of a server", () => {
  it("is made of what a person types", () => {
    expect(toServerName(" Mon Serveur À moi! ")).toBe("mon-serveur-a-moi");
    expect(toServerName("a".repeat(40))).toHaveLength(24);
    expect(toServerName("x".repeat(23) + "-y")).toBe("x".repeat(23));
    expect(toServerName("___")).toBe("");
  });
  it("proposes a variable for the token", () => {
    expect(bearerVariable("my-api")).toBe("MCP_MY_API_TOKEN");
    expect(bearerVariable("")).toBe("MCP_SERVER_TOKEN");
  });
  it("refuses the variables the server refuses", () => {
    for (const bad of ["PATH", "HOME", "LD_PRELOAD", "VELOCE_X", "1A", "A-B", ""]) {
      expect(variableAllowed(bad), bad).toBe(false);
    }
    expect(variableAllowed("GITHUB_TOKEN")).toBe(true);
  });
});

describe("the form of a stdio server", () => {
  it("needs a name and a command", () => {
    expect(validate(stdio())).toBeNull();
    expect(validate({ ...stdio(), name: "" })).toBe("name");
    expect(validate({ ...stdio(), name: "Files" })).toBe("name");
    expect(validate({ ...stdio(), name: "a_b" })).toBe("name");
    expect(validate({ ...stdio(), command: "  " })).toBe("command");
  });
  it("refuses a name that exists, unless the server is being changed", () => {
    expect(validate(stdio(), ["files"])).toBe("name_taken");
    expect(validate({ ...stdio(), existing: true }, ["files"])).toBeNull();
  });
  it("reads arguments and variables line by line", () => {
    const form = { ...stdio(), args: " -y \n\n@scope/server\n/tmp ", env: "A=1\nB = two=2 " };
    expect(validate(form)).toBeNull();
    expect(toDeclaration(form)).toEqual({
      command: "npx",
      args: ["-y", "@scope/server", "/tmp"],
      env: { A: "1", B: "two=2" },
    });
    expect(parseEnv("novalue")).toBeUndefined();
    expect(parseEnv("=x")).toBeUndefined();
    expect(parseEnv("1A=x")).toBeUndefined();
    expect(validate({ ...stdio(), env: "oops" })).toBe("env");
    expect(validate({ ...stdio(), args: "x\n".repeat(65) })).toBe("args");
  });
  it("checks the secret variables", () => {
    const rows = (...names: string[]) => names.map((name) => ({ name, value: "", set: false }));
    expect(validate({ ...stdio(), secrets: rows("TOKEN", "TOKEN") })).toBe("secret_twice");
    expect(validate({ ...stdio(), secrets: rows("PATH") })).toBe("secret_name");
    expect(validate({ ...stdio(), secrets: rows("") })).toBe("secret_name");
    expect(validate({ ...stdio(), secrets: rows("TOKEN") })).toBeNull();
  });
  it("leaves out what is empty, and keeps cwd only when it is not the default", () => {
    expect(toDeclaration(stdio())).toEqual({ command: "npx" });
    expect(toDeclaration({ ...stdio(), cwd: "global", timeout: "30", maxOutput: "2000" })).toEqual({
      command: "npx",
      cwd: "global",
      timeout_s: 30,
      max_output: 2000,
    });
  });
  it("checks the limits", () => {
    expect(validate({ ...stdio(), timeout: "0" })).toBe("timeout");
    expect(validate({ ...stdio(), timeout: "601" })).toBe("timeout");
    expect(validate({ ...stdio(), timeout: "1.5" })).toBe("timeout");
    expect(validate({ ...stdio(), timeout: "600" })).toBeNull();
    expect(validate({ ...stdio(), maxOutput: "100001" })).toBe("max_output");
    expect(validate({ ...stdio(), maxOutput: "abc" })).toBe("max_output");
  });
  it("splits the tool patterns on spaces, commas and lines", () => {
    const form = { ...stdio(), allow: "read_*, list_*\nget", deny: "delete_*" };
    expect(toDeclaration(form)).toMatchObject({
      allow_tools: ["read_*", "list_*", "get"],
      deny_tools: ["delete_*"],
    });
  });
});

describe("the form of an HTTP server", () => {
  it("needs an address", () => {
    expect(validate(http())).toBeNull();
    for (const bad of ["", "ftp://x", "mcp.example.com", "https://", "https://u:p@x.com", "https://a b.com"]) {
      expect(validate({ ...http(), url: bad }), bad).toBe("url");
    }
    expect(toDeclaration(http())).toEqual({ url: "https://mcp.example.com/mcp" });
  });
  it("sends the name of the variable of a fixed token, never the token", () => {
    const form = {
      ...http(),
      auth: "bearer" as const,
      bearer: { name: "NOTION_TOKEN", value: "  secret-1  ", set: false },
    };
    expect(validate(form)).toBeNull();
    expect(toDeclaration(form)).toEqual({ url: "https://mcp.example.com/mcp", bearer_env: "NOTION_TOKEN" });
    expect(JSON.stringify(toDeclaration(form))).not.toContain("secret-1");
    expect(secretsOf(form)).toEqual({ NOTION_TOKEN: "secret-1" });
    expect(validate({ ...form, bearer: { ...form.bearer, name: "PATH" } })).toBe("bearer_name");
  });
  it("describes OAuth with an optional client", () => {
    const form = {
      ...http(),
      auth: "oauth" as const,
      clientId: " abc ",
      scopes: "read write",
      clientSecret: { name: "NOTION_SECRET", value: "s3", set: false },
    };
    expect(validate(form)).toBeNull();
    expect(toDeclaration(form)).toEqual({
      url: "https://mcp.example.com/mcp",
      auth: "oauth",
      client_id: "abc",
      client_secret_env: "NOTION_SECRET",
      scopes: ["read", "write"],
    });
    expect(secretsOf(form)).toEqual({ NOTION_SECRET: "s3" });
    expect(toDeclaration({ ...http(), auth: "oauth" })).toEqual({ url: "https://mcp.example.com/mcp", auth: "oauth" });
  });
  it("does not send what belongs to the other transport", () => {
    const form = { ...http(), command: "npx", args: "x", env: "A=1", secrets: [{ name: "T", value: "v", set: false }] };
    expect(toDeclaration(form)).toEqual({ url: "https://mcp.example.com/mcp" });
    expect(secretsOf(form)).toEqual({});
  });
});

describe("secrets in a form that changes a server", () => {
  const server: McpEditable = {
    name: "files",
    scope: "global",
    transport: "stdio",
    config: { command: "npx", env_from: ["TOKEN", "OTHER"] },
    secrets: [
      { name: "TOKEN", set: true },
      { name: "OTHER", set: false },
    ],
    revision: "abcd",
  };
  it("never holds a value, only whether there is one", () => {
    const form = fromServer(server);
    expect(form.existing).toBe(true);
    expect(form.secrets).toEqual([
      { name: "TOKEN", value: "", set: true },
      { name: "OTHER", value: "", set: false },
    ]);
    expect([...form.secrets, form.bearer, form.clientSecret].every((r) => r.value === "")).toBe(true);
    expect(secretsOf(form)).toEqual({});
    expect(missingSecrets(form)).toEqual(["OTHER"]);
  });
  it("sends only what was typed, and keeps the others", () => {
    const form = fromServer(server);
    form.secrets[1].value = " new ";
    expect(secretsOf(form)).toEqual({ OTHER: "new" });
    expect(missingSecrets(form)).toEqual([]);
    expect(toDeclaration(form)).toEqual({ command: "npx", env_from: ["TOKEN", "OTHER"] });
  });
  it("gives back what it was given", () => {
    const full: McpEditable = {
      name: "x",
      scope: "global",
      transport: "stdio",
      config: {
        command: "run",
        args: ["a", "b"],
        env: { K: "v" },
        env_from: ["T"],
        cwd: "global",
        timeout_s: 10,
        max_output: 500,
        allow_tools: ["a*"],
        deny_tools: ["b*"],
      },
      secrets: [{ name: "T", set: true }],
      revision: "r",
    };
    expect(toDeclaration(fromServer(full))).toEqual(full.config);
    const web: McpEditable = {
      name: "w",
      scope: "global",
      transport: "http",
      config: { url: "https://h.example/mcp", auth: "oauth", client_id: "c", client_secret_env: "S", scopes: ["a", "b"] },
      secrets: [{ name: "S", set: true }],
      revision: "r",
    };
    const form = fromServer(web);
    expect(form.clientSecret).toEqual({ name: "S", value: "", set: true });
    expect(toDeclaration(form)).toEqual(web.config);
  });
});

describe("the state of the servers", () => {
  const info = (name: string, more: Partial<McpServerInfo> = {}): McpServerInfo => ({
    name,
    scope: "global",
    transport: "stdio",
    config: { command: "x" },
    secrets: [],
    revision: "r",
    auth: "none",
    target: "x",
    bots: [],
    state: "idle",
    tools: null,
    tokens: null,
    error: null,
    oauth: null,
    ...more,
  });
  const news = (name: string, more: Partial<McpState>): McpState => ({
    name,
    state: "ready",
    tools: null,
    tokens: null,
    error: null,
    oauth: null,
    ...more,
  });

  it("follows the notifications", () => {
    const list = [info("a"), info("b")];
    const next = applyState(list, news("b", { state: "failed", error: "boom" }));
    expect(next[1]).toMatchObject({ state: "failed", error: "boom", config: { command: "x" } });
    expect(next[0]).toBe(list[0]);
  });
  it("drops a deleted server and ignores an unknown one", () => {
    const list = [info("a"), info("b")];
    expect(applyState(list, news("a", { state: "deleted" })).map((s) => s.name)).toEqual(["b"]);
    expect(applyState(list, news("zzz", {}))).toBe(list);
  });
  it("keeps the count of the tools when the first `ready` has none", () => {
    const list = [info("a", { state: "ready", tools: 12, tokens: 3000 })];
    const first = applyState([info("a", { state: "starting" })], news("a", { tools: 0, tokens: 0 }));
    expect(first[0]).toMatchObject({ state: "ready", tools: 0 });
    const again = applyState(list, news("a", { tools: 0, tokens: 0 }));
    expect(again[0]).toMatchObject({ tools: 12, tokens: 3000 });
    expect(applyState(list, news("a", { tools: 5, tokens: 100 }))[0]).toMatchObject({ tools: 5, tokens: 100 });
  });
  it("does not carry the result of a sign-in into the list", () => {
    const next = applyState([info("a")], { ...news("a", {}), result: "connected" });
    expect("result" in next[0]).toBe(false);
  });
  it("colours the states", () => {
    expect(stateTone("ready")).toBe("ok");
    expect(stateTone("failed")).toBe("danger");
    expect(stateTone("reconnect")).toBe("accent");
    expect(stateTone("idle")).toBe("neutral");
  });
});

describe("the address of a sign-in", () => {
  it("is https, or this machine", () => {
    expect(authorizeUrlAllowed("https://auth.example.com/authorize?x=1")).toBe(true);
    expect(authorizeUrlAllowed("http://127.0.0.1:9000/authorize")).toBe(true);
    expect(authorizeUrlAllowed("http://localhost/a")).toBe(true);
    for (const bad of [
      "http://auth.example.com/a",
      "javascript:alert(1)",
      "data:text/html,x",
      "https://user:pw@auth.example.com/a",
      "//auth.example.com",
      "",
      "not a url",
    ]) {
      expect(authorizeUrlAllowed(bad), bad).toBe(false);
    }
  });
});

describe("a change made elsewhere", () => {
  it("is a revision that is not the one sent", () => {
    expect(wasChanged("a", "b")).toBe(true);
    expect(wasChanged("a", null)).toBe(true);
    expect(wasChanged("a", "a")).toBe(false);
    expect(wasChanged(null, "a")).toBe(false);
  });
  it("names the project bots a removal touches", () => {
    expect(projectBots([{ name: "a", project: false }, { name: "b", project: true }])).toEqual(["b"]);
  });
});

describe("the block an issue opens", () => {
  it("is the one of its field", () => {
    const blockOf = (form: Parameters<typeof validate>[0]) => {
      const issue = validate(form);
      return issue && issueBlock(issue);
    };
    expect(blockOf(stdio())).toBeNull();
    expect(blockOf({ ...stdio(), name: "" })).toBe("connection");
    expect(blockOf({ ...stdio(), command: "" })).toBe("connection");
    expect(blockOf({ ...stdio(), env: "nope" })).toBe("connection");
    expect(blockOf({ ...http(), url: "nope" })).toBe("connection");
    expect(blockOf({ ...stdio(), secrets: [{ name: "PATH", value: "", set: false }] })).toBe("secrets");
    expect(blockOf({ ...http(), auth: "bearer" })).toBe("secrets");
    expect(blockOf({ ...stdio(), timeout: "0" })).toBe("limits");
    expect(blockOf({ ...stdio(), maxOutput: "lots" })).toBe("limits");
  });
});

describe("a server written by hand in the file", () => {
  const config = {
    command: "sh",
    args: ["-c", "set -e\nexec server", "", " spaced "],
    env: { GREETING: " hello ", TEXT: "one\nB=two" },
  };
  const editable = { name: "hand", transport: "stdio", config, secrets: [], revision: "r" } as unknown as McpEditable;

  it("keeps the arguments and variables that nobody touched", () => {
    const form = { ...fromServer(editable), timeout: "30" };
    expect(validate(form)).toBeNull();
    expect(toDeclaration(form)).toEqual({ ...config, timeout_s: 30 });
  });
  it("reads what was typed instead", () => {
    const form = { ...fromServer(editable), args: "-v", env: "A=1" };
    expect(toDeclaration(form)).toEqual({ command: "sh", args: ["-v"], env: { A: "1" } });
  });
});
