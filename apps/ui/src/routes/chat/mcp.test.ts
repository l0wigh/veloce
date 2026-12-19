import { describe, expect, it } from "vitest";
import core from "../../../../../crates/veloce-i18n/locales/en/core.toml?raw";
import { mcpNotice, LOGIN, RECONNECT } from "./mcpNotice";
import { baseName, externalName, lookOf } from "./toolkit";
import { describe as describeCall, lastChange, title } from "./tools";

describe("the tools of an MCP server", () => {
  it("tells the server from the bridge of Claude Code", () => {
    expect(externalName("mcp__github__create_issue")).toEqual({ server: "github", tool: "create_issue" });
    // The tool may hold `__` itself.
    expect(externalName("mcp__notes__a__b")).toEqual({ server: "notes", tool: "a__b" });
    expect(externalName("mcp__veloce__read")).toBeNull();
    expect(externalName("read")).toBeNull();
    expect(externalName("mcp__x")).toBeNull();
  });

  it("folds the bridge to the tool, never a server of the user", () => {
    expect(baseName("mcp__veloce__read")).toBe("read");
    expect(baseName("mcp__github__write")).toBe("mcp__github__write");
    expect(lookOf(baseName("mcp__veloce__read")).icon).toBe("tool-read");
  });

  it("names it `server › tool`, with the look of the external tools", () => {
    const call = describeCall("mcp__github__create_issue", { title: "Bug", body: "x" });
    expect(title(call)).toBe("github \u203a create_issue");
    expect(call.target).toBe("Bug");
    expect(lookOf("mcp__github__create_issue")).toMatchObject({ family: "external", icon: "tool-external" });
    expect(lookOf("mcp__github__write").family).toBe("external");
    expect(lookOf("nothing").family).toBe("other");
    expect(title(describeCall("mcp__veloce__read", { path: "a" }))).toBe("Read a file");
  });

  it("does not take a tool of a server for a file written", () => {
    const turn = {
      blocks: [
        {
          kind: "tool",
          callId: "1",
          name: "mcp__github__write",
          args: {},
          result: { content: "ok", isError: false },
        },
      ],
    } as never;
    expect(lastChange(turn)).toBeNull();
  });
});

describe("the lines about a server that could not be used", () => {
  it("reads them back", () => {
    expect(mcpNotice("MCP server github unavailable: timed out")).toEqual({
      server: "github",
      kind: "unavailable",
      reason: "timed out",
    });
    expect(mcpNotice(`MCP server notion unavailable: ${LOGIN}`)?.kind).toBe("login");
    expect(mcpNotice(`MCP server notion unavailable: ${RECONNECT}`)?.kind).toBe("reconnect");
    expect(mcpNotice("Something else")).toBeNull();
    expect(mcpNotice("MCP server Bad Name unavailable: x")).toBeNull();
  });

  it("still matches what the server writes", () => {
    // The words are the English of `core.toml`: if they change, this reading must too.
    const line = (key: string) => new RegExp(`^${key} = "(.*)"$`, "m").exec(core)![1];
    expect(line("mcp.unavailable")).toBe("MCP server {name} unavailable: {reason}");
    expect(line("mcp.login")).toBe(LOGIN);
    expect(line("mcp.reconnect")).toBe(RECONNECT);
  });
});
