import { describe, expect, it } from "vitest";
import { mcpChoices, toggleServer, withState } from "./mcp";
import { blankSpec, toForm, toSpec } from "./form";

describe("the MCP servers of a bot", () => {
  const servers = [
    { name: "github", state: "ready" as const },
    { name: "notes", state: "idle" as const },
  ];

  it("lists the declared servers, then the ones that are gone", () => {
    expect(mcpChoices(servers, ["gone", "notes"])).toEqual([
      { name: "github", state: "ready" },
      { name: "notes", state: "idle" },
      { name: "gone", state: null },
    ]);
  });

  it("adds and removes a server once", () => {
    expect(toggleServer(["a"], "b", true)).toEqual(["a", "b"]);
    expect(toggleServer(["a", "b"], "b", true)).toEqual(["a", "b"]);
    expect(toggleServer(["a", "b"], "a", false)).toEqual(["b"]);
    expect(toggleServer(["a"], "x", false)).toEqual(["a"]);
  });

  it("follows the state a notification gives, and a server removed", () => {
    expect(withState(servers, { name: "notes", state: "failed" })[1].state).toBe("failed");
    expect(withState(servers, { name: "github", state: "deleted" }).map((s) => s.name)).toEqual(["notes"]);
    expect(withState(servers, { name: "other", state: "ready" })).toEqual(servers);
  });

  it("keeps the servers of a bot through the form", () => {
    const spec = { ...blankSpec(), name: "a", mcp: ["github"] };
    const form = toForm(spec);
    expect(form.mcp).toEqual(["github"]);
    form.mcp = toggleServer(form.mcp, "notes", true);
    expect(toSpec(form, spec).mcp).toEqual(["github", "notes"]);
    // A bot without the field has none, and stays without it.
    expect(toSpec(toForm(blankSpec()), blankSpec())).not.toHaveProperty("mcp");
    expect(toForm(blankSpec()).mcp).toEqual([]);
  });
});
