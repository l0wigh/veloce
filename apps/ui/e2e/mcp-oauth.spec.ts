// Signing in to an MCP server from the Settings page, against the test server
// that is also its own authorization server (`MCP_OAUTH=1`): the browser is
// sent back at once, as if the human had agreed.
import { spawn, type ChildProcess } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { bot, DESKTOP, expect, test as base, PHONE } from "./veloce";

const SERVER = resolve(import.meta.dirname, "../../../target/debug/examples/mcp-test-server");

/** The provider and the MCP server behind its token, on a free port. */
async function provider(): Promise<{ url: string; stop: () => void }> {
  const child: ChildProcess = spawn(SERVER, [], {
    env: { PATH: process.env.PATH, MCP_HTTP: "127.0.0.1:0", MCP_OAUTH: "1" },
    stdio: ["ignore", "pipe", "inherit"],
  });
  const address = await new Promise<string>((done, failed) => {
    child.once("error", failed);
    child.stdout!.once("data", (d) => done(/listening (\S+)/.exec(String(d))![1]));
  });
  return { url: `http://${address}`, stop: () => child.kill("SIGKILL") };
}

const revoked = (url: string): Promise<string[]> => fetch(`${url}/_revoked`).then((r) => r.json());

const test = base.extend<{ remote: { url: string } }>({
  // eslint-disable-next-line no-empty-pattern
  remote: async ({}, use) => {
    const running = await provider();
    await use(running);
    running.stop();
  },
});

test("sign in by the window of the provider, sign out", async ({ veloce, browsers, remote }) => {
  await veloce.install({ atlas: bot("atlas") });
  await veloce.rpc("mcp.save", { name: "remote", config: { url: `${remote.url}/mcp`, auth: "oauth" } });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/settings/mcp");
  const card = page.locator('[data-server="remote"]');
  await expect(card).toContainText("Not signed in");
  // Nothing to paste: the browser can reach this server.
  const [popup] = await Promise.all([
    page.waitForEvent("popup"),
    card.getByRole("button", { name: "Sign in", exact: true }).click(),
  ]);
  await expect(card).toContainText("Signed in");
  await expect(page.getByText("remote: signed in.")).toBeVisible();
  await expect(card.getByText("Finish sign-in")).toBeHidden();
  await popup.close();
  await expect(card.getByRole("button", { name: "Sign out" })).toBeVisible();
  expect(readFileSync(join(veloce.data, "config.toml"), "utf8")).not.toContain("at-");

  // The tokens work: the server is tested with them.
  await card.getByRole("button", { name: "Test", exact: true }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText("Connected to")).toBeVisible();
  await expect(dialog.getByText(/echo/).first()).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).last().click();

  await card.getByRole("button", { name: "Sign out" }).click();
  await expect(card).toContainText("Not signed in");
  await expect(page.getByText("remote: signed out.")).toBeVisible();
  // The provider was told.
  await expect.poll(() => revoked(remote.url).then((r) => r.length)).toBeGreaterThan(0);
  await expect(card.getByRole("button", { name: "Sign in", exact: true })).toBeVisible();
});

test("without a public address, the address of the return is pasted", async ({ veloce, browsers, remote }) => {
  await veloce.install({ atlas: bot("atlas") });
  // No `public_url`: the provider is told to come back to `localhost`.
  await veloce.stop();
  const file = join(veloce.data, "config.toml");
  writeFileSync(file, readFileSync(file, "utf8").replace(/^public_url = .*$/m, ""));
  await veloce.start();
  await veloce.rpc("mcp.save", { name: "remote", config: { url: `${remote.url}/mcp`, auth: "oauth" } });
  const page = await browsers.paired(PHONE);
  // The browser of this human cannot reach the return address: the provider's
  // answer is read, and the page shows nothing (a human would copy its address).
  let back = "";
  await page.context().route(`${remote.url}/authorize*`, async (route) => {
    const answer = await route.fetch({ maxRedirects: 0 });
    back = answer.headers()["location"] ?? "";
    await route.fulfill({ status: 200, contentType: "text/html", body: "<p>unreachable</p>" });
  });
  await page.goto("/settings/mcp");
  const card = page.locator('[data-server="remote"]');
  await card.getByRole("button", { name: "Sign in", exact: true }).click();
  const field = card.getByLabel(/^Address of the page/);
  await expect(field).toBeVisible();
  await expect.poll(() => back).toContain("code=");

  // Something else than the address: refused, and still waiting.
  await field.fill("not an address");
  await card.getByRole("button", { name: "Finish sign-in" }).click();
  await expect(card.getByText(/not.*address|cannot|invalid/i).first()).toBeVisible();
  await expect(card).toContainText("Not signed in");

  await field.fill(back);
  await card.getByRole("button", { name: "Finish sign-in" }).click();
  await expect(card).toContainText("Signed in");
  await expect(field).toBeHidden();
  // Signed out again.
  await card.getByRole("button", { name: "Sign out" }).click();
  await expect(card).toContainText("Not signed in");
});
