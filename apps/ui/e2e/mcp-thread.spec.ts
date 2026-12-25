// The MCP servers in the bot editor and in the thread: the tool line, the
// request for permission, "Always allow", and the lines about a server that
// could not be used.
import type { Page } from "@playwright/test";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { look, newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, MOCK, PHONE, test } from "./veloce";

/** An MCP server over stdio, built by `build.ts`. */
const SERVER = resolve(import.meta.dirname, "../../../target/debug/examples/mcp-test-server");

const read = (path: string) => {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return "";
  }
};

const call = (tool: string, args: object = {}) => `!call mcp__demo__${tool} ${JSON.stringify(args)}`;
const config = `${MOCK}\n[mcp.demo]\ncommand = "${SERVER}"\n`;
/** A bot that asks before every action, with the server. */
const careful = `${bot("careful", "strict")}mcp = ["demo"]\n`;

/** The servers are in the third tab of the bot editor. */
const openRights = (page: Page) => page.getByRole("tab", { name: "Rights & MCP" }).click();

test("the editor of a bot offers the servers", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") }, config);
  const page = await browsers.paired(PHONE);
  await page.goto("/bots/atlas");
  await openRights(page);
  const choice = page.locator("[data-mcp-choice]");
  await expect(choice.getByRole("checkbox", { name: "demo" })).not.toBeChecked();
  await expect(choice.getByText("Not started")).toBeVisible();
  await choice.getByRole("checkbox", { name: "demo" }).check();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/\/bots$/);
  expect(read(join(veloce.data, "bots/atlas.toml"))).toContain('mcp = ["demo"]');

  // A server added from elsewhere appears, and one removed leaves the bot's list.
  await page.goto("/bots/atlas");
  await openRights(page);
  await expect(choice.getByRole("checkbox", { name: "demo" })).toBeChecked();
  await veloce.rpc("mcp.save", { name: "extra", config: { command: SERVER } });
  await expect(choice.getByRole("checkbox", { name: "extra" })).not.toBeChecked();
  await choice.getByRole("checkbox", { name: "demo" }).uncheck();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/\/bots$/);
  expect(read(join(veloce.data, "bots/atlas.toml"))).not.toContain("demo");
});

test("a tool of a server asks with its server, and Always allow writes one rule", async ({
  veloce,
  browsers,
}) => {
  await veloce.install({ careful }, config);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "careful");

  await say(page, "careful", call("echo", { text: "hello" }));
  const request = await look(page);
  await expect(request).toContainText("demo \u203a echo");
  await expect(request).toContainText("MCP server demo");
  await expect(request).toContainText("hello");
  const always = request.getByRole("button", { name: "Always allow" });
  const allow = request.getByRole("button", { name: "Allow", exact: true });
  await expect(always).toBeDisabled();
  await request.getByText("hello").scrollIntoViewIfNeeded();
  // Once: no rule.
  await expect(allow).toBeEnabled();
  await allow.click();
  await expect(request).toBeHidden();
  expect(read(join(veloce.data, "policy.toml"))).toBe("");

  // The line of the thread, folded once done: server, tool, and what the server answered.
  const steps = page.getByRole("button", { name: /^\d+ actions?$/ });
  await expect(steps).toHaveText("1 action");
  await expect(steps).toHaveAttribute("aria-expanded", "false");
  await expect(page.getByRole("button", { name: /demo \u203a echo/ })).toHaveCount(0);
  await steps.click();
  const line = page.getByRole("button", { name: /demo \u203a echo/ }).first();
  await expect(line).toBeVisible();
  await line.click();
  await expect(page.getByText("hello", { exact: true }).last()).toBeVisible();

  // For good: one rule for this tool, nothing wider.
  await say(page, "careful", call("echo", { text: "again" }));
  await look(page);
  await expect(request).toBeVisible();
  await request.getByText("again").scrollIntoViewIfNeeded();
  await expect(always).toBeEnabled();
  await always.click();
  await expect(request).toBeHidden();
  const rules = read(join(veloce.data, "policy.toml"));
  expect(rules).toContain('tool = "mcp__demo__echo"');
  expect(rules).toContain('action = "allow"');
  expect(rules.match(/\[\[rules\]\]/g)).toHaveLength(1);

  // The next turn does not ask for it, and still asks for the other tools.
  await say(page, "careful", call("echo", { text: "third" }));
  await expect(steps).toHaveCount(3);
  await expect(request).toBeHidden();
  await say(page, "careful", call("pid"));
  await look(page);
  await expect(request).toContainText("demo \u203a pid");
  await expect(request.getByRole("button", { name: "Deny" })).toBeVisible();
});

test("a server that cannot start, and one to sign in to, are said in the thread", async ({
  veloce,
  browsers,
}) => {
  const bad = `${MOCK}\n[mcp.broken]\ncommand = "/nonexistent/server"\n\n[mcp.remote]\nurl = "http://127.0.0.1:9/mcp"\nauth = "oauth"\n`;
  await veloce.install({ careful: `${bot("careful", "strict")}mcp = ["broken", "remote"]\n` }, bad);
  const page = await browsers.paired(PHONE);
  await newConversation(page, "careful");
  await say(page, "careful", "hello");
  const failed = page.locator('[data-mcp-notice="unavailable"]');
  await expect(failed).toContainText("MCP server broken unavailable");
  const login = page.locator('[data-mcp-notice="login"]');
  await expect(login).toContainText("MCP server remote: sign in to use it.");
  await login.getByRole("link", { name: "Open Settings" }).click();
  await expect(page).toHaveURL(/\/settings\/mcp$/);
  await expect(page.locator('[data-server="remote"]')).toContainText("Not signed in");
});

for (const [label, options] of [
  ["390", { ...PHONE }],
  ["1000", { ...DESKTOP, viewport: { width: 1000, height: 800 } }],
] as const) {
  test(`the editor, the request and the lines fit in ${label} px`, async ({ veloce, browsers }) => {
    const long = "x".repeat(150);
    const name = "a-server-with-long-name";
    const text = `${config}\n[mcp.${name}]\ncommand = "${SERVER}"\n\n[mcp.broken]\ncommand = "/nonexistent/${long}"\n`;
    await veloce.install({ careful: `${bot("careful", "strict")}mcp = ["demo", "broken", "${name}"]\n` }, text);
    const page = await browsers.paired(options);
    const view = page.viewportSize()!;
    const measure = (selector: string) =>
      page.evaluate((s) => {
        const e = document.querySelector(s) as HTMLElement;
        const r = e.getBoundingClientRect();
        return {
          left: Math.round(r.left),
          right: Math.round(r.right),
          top: Math.round(r.top),
          bottom: Math.round(r.bottom),
          scroll: e.scrollWidth,
          client: e.clientWidth,
        };
      }, selector);
    const fits = (box: { left: number; right: number; scroll: number; client: number }, what: string) => {
      console.log(`${label} ${what}`, box);
      expect(box.left, what).toBeGreaterThanOrEqual(0);
      expect(box.right, what).toBeLessThanOrEqual(view.width);
      expect(box.scroll, what).toBeLessThanOrEqual(box.client);
    };

    // The editor, with three servers ticked.
    await page.goto("/bots/careful");
    await openRights(page);
    const choice = page.locator("[data-mcp-choice]");
    await expect(choice.getByRole("checkbox", { name })).toBeChecked();
    await choice.scrollIntoViewIfNeeded();
    fits(await measure("[data-mcp-choice]"), "editor choice");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(view.width);

    // The thread: a long tool name, a long argument, the line of a server that cannot start.
    await newConversation(page, "careful");
    // The test server has two tools with a name of 91 characters: the model sees it cut, with a hash.
    const original = `${"z".repeat(90)}1`;
    const hash = createHash("sha256").update(`${name}\0${original}`).digest("hex").slice(0, 6);
    const shown = `mcp__${name}__${original}`.slice(0, 57) + `_${hash}`;
    await say(page, "careful", `!call ${shown} ${JSON.stringify({ text: long })}`);
    const request = await look(page);
    await expect(request).toContainText(name);
    await request.getByText(long).first().scrollIntoViewIfNeeded();
    fits(await measure("dialog[open]"), "request");
    const buttons = request.getByRole("button", { name: "Always allow" });
    await expect(buttons).toBeEnabled();
    await expect(buttons).toBeInViewport();
    await expect(request.getByRole("button", { name: "Deny" })).toBeInViewport();
    await request.getByRole("button", { name: "Deny" }).click();
    await expect(request).toBeHidden();
    const line = page.locator('[data-mcp-notice="unavailable"]').first();
    await expect(line).toBeVisible();
    await line.scrollIntoViewIfNeeded();
    fits(await measure('[data-mcp-notice="unavailable"]'), "notice");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(view.width);
    // Refused: its line stays in view, without unfolding anything.
    await page.getByRole("button", { name: new RegExp(`${name} \u203a`) }).first().scrollIntoViewIfNeeded();
    const tool = await page.evaluate(() => {
      const e = [...document.querySelectorAll("button")].find((b) => /\u203a/.test(b.textContent ?? ""))!;
      const r = e.getBoundingClientRect();
      return { left: Math.round(r.left), right: Math.round(r.right), scroll: e.scrollWidth, client: e.clientWidth };
    });
    fits(tool, "tool line");
  });
}
