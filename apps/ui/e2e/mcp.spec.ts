import { readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

/** An MCP server over stdio, built by `build.ts`. */
const SERVER = resolve(import.meta.dirname, "../../../target/debug/examples/mcp-test-server");
const SECRET = "sekret-value-1";

const read = (path: string) => {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return "";
  }
};

test("add, test, enable and remove a server", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/mcp");
  await expect(page.getByText("No server yet.")).toBeVisible();

  await page.getByRole("button", { name: "Add a server" }).click();
  const dialog = page.getByRole("dialog");
  const name = dialog.getByLabel(/^Name/);
  await name.fill("Demo Server");
  await expect(name).toHaveValue("demo-server");
  await dialog.getByLabel(/^Command/).fill(SERVER);
  await dialog.getByRole("button", { name: "Add a variable" }).click();
  await dialog.getByLabel(/^Variable name/).fill("DEMO_TOKEN");
  await dialog.getByLabel(/^Value/).fill(SECRET);

  // The draft is tested before it is saved: nothing is written.
  await dialog.getByRole("button", { name: "Test", exact: true }).click();
  await expect(dialog.getByText("Connected to")).toBeVisible();
  await expect(dialog.getByText("read_thing")).toBeVisible();
  await expect(dialog.getByText("read only")).toBeVisible();
  expect(read(join(veloce.data, "config.toml"))).not.toContain("demo-server");
  expect(read(join(veloce.data, "env"))).not.toContain(SECRET);

  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page.getByText("demo-server saved.")).toBeVisible();
  await expect(dialog).toBeHidden();
  const card = page.locator('[data-server="demo-server"]');
  await expect(card).toContainText("Not started");

  // The secret went to the env file only, and the page never shows it.
  const config = read(join(veloce.data, "config.toml"));
  expect(config).toContain("[mcp.demo-server]");
  expect(config).toContain('env_from = ["DEMO_TOKEN"]');
  expect(config).not.toContain(SECRET);
  expect(read(join(veloce.data, "env"))).toContain(`DEMO_TOKEN=${SECRET}`);
  await expect(page.locator("body")).not.toContainText(SECRET);

  await card.getByRole("button", { name: "Edit" }).click();
  await expect(dialog.getByText("DEMO_TOKEN · set")).toBeVisible();
  await expect(dialog.getByLabel(/^Value/)).toHaveValue("");
  await expect(dialog.getByLabel(/^Name/)).toBeDisabled();
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(dialog).toBeHidden();

  // A saved server is tested by its name.
  await card.getByRole("button", { name: "Test", exact: true }).click();
  await expect(dialog.getByText("Test of demo-server")).toBeVisible();
  await expect(dialog.getByText("Connected to")).toBeVisible();
  await dialog.getByRole("button", { name: "Close" }).last().click();
  await expect(dialog).toBeHidden();

  // One tick per bot.
  await card.getByRole("checkbox", { name: "atlas" }).check();
  await expect
    .poll(() => read(join(veloce.data, "bots/atlas.toml")))
    .toContain('mcp = ["demo-server"]');

  // The removal says whom it touches, and keeps the variable of the env file.
  await card.getByRole("button", { name: "Remove" }).click();
  await expect(dialog.getByText("Bots that lose it: atlas.")).toBeVisible();
  await dialog.getByRole("button", { name: "Remove" }).click();
  await expect(card).toBeHidden();
  await expect(page.getByText("No server yet.")).toBeVisible();
  expect(read(join(veloce.data, "config.toml"))).not.toContain("demo-server");
  expect(read(join(veloce.data, "bots/atlas.toml"))).not.toContain("demo-server");
  expect(read(join(veloce.data, "env"))).toContain("DEMO_TOKEN");
});

test("another window and a stale form", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/mcp");
  await expect(page.getByText("No server yet.")).toBeVisible();

  // Added from elsewhere: it appears without a reload.
  const saved = await veloce.rpc<{ revision: string }>("mcp.save", {
    name: "other",
    config: { command: SERVER },
  });
  const card = page.locator('[data-server="other"]');
  await expect(card).toBeVisible();

  await card.getByRole("button", { name: "Edit" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.getByLabel(/^Command/).fill(`${SERVER} --changed-here`);
  await veloce.rpc("mcp.save", {
    name: "other",
    config: { command: SERVER, timeout_s: 30 },
    revision: saved.revision,
  });
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(dialog.getByText(/changed elsewhere/)).toBeVisible();
  expect(read(join(veloce.data, "config.toml"))).not.toContain("--changed-here");
  await expect(dialog.getByRole("button", { name: "Save", exact: true })).toBeDisabled();

  await dialog.getByRole("button", { name: "Reload" }).click();
  await expect(dialog.getByText(/changed elsewhere/)).toBeHidden();
  await dialog.getByText("Limits and tools").click();
  await expect(dialog.getByLabel(/^Seconds per call/)).toHaveValue("30");
  await expect(dialog.getByLabel(/^Command/)).toHaveValue(SERVER);
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(dialog).toBeHidden();

  // Removed from elsewhere.
  await veloce.rpc("mcp.delete", { name: "other" });
  await expect(card).toBeHidden();
});

test("a client secret under another name is not said to be set", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await veloce.rpc("mcp.save", {
    name: "remote",
    config: { url: "https://mcp.example.com/mcp", auth: "oauth", client_id: "me", client_secret_env: "A_SECRET" },
    secrets: { A_SECRET: SECRET },
  });
  await page.goto("/settings/mcp");
  await page.locator('[data-server="remote"]').getByRole("button", { name: "Edit" }).click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByText("A_SECRET · set")).toBeVisible();
  await dialog.getByLabel(/^Variable of the client secret/).fill("B_SECRET");
  await expect(dialog.getByText("B_SECRET · not set")).toBeVisible();
});

test("a sign-in that cannot begin says why", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  await veloce.rpc("mcp.save", {
    name: "remote",
    config: { url: "http://127.0.0.1:9/mcp", auth: "oauth" },
  });
  const page = await browsers.paired(PHONE);
  await page.goto("/settings/mcp");
  const card = page.locator('[data-server="remote"]');
  await expect(card).toContainText("Not signed in");
  await card.getByRole("button", { name: "Sign in" }).click();
  await expect(page.locator(".toast.danger")).toBeVisible();
  // Nothing to finish: no address to paste.
  await expect(card.getByText("Finish sign-in")).toBeHidden();
  await expect(card.getByRole("button", { name: "Sign in" })).toBeVisible();
});

for (const [label, options] of [
  ["390", { ...PHONE }],
  ["1000", { ...DESKTOP, viewport: { width: 1000, height: 800 } }],
] as const) {
  test(`the page and the form fit in ${label} px`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas") });
    const long = "x".repeat(150);
    await veloce.rpc("mcp.save", {
      name: "wide-server",
      config: { command: `/very/long/path/${long}/server`, args: [long], env_from: [`VAR_${long}`.slice(0, 60)] },
    });
    await veloce.rpc("mcp.save", { name: "web", config: { url: `https://example.com/${long}/mcp`, auth: "oauth" } });
    const page = await browsers.paired(options);
    await page.goto("/settings/mcp");
    const card = page.locator('[data-server="wide-server"]');
    await card.scrollIntoViewIfNeeded();
    const width = (selector: string) =>
      page.evaluate((s) => {
        const e = document.querySelector(s) as HTMLElement;
        const r = e.getBoundingClientRect();
        return { left: Math.round(r.left), right: Math.round(r.right), scroll: e.scrollWidth, client: e.clientWidth };
      }, selector);
    const view = page.viewportSize()!.width;
    const page1 = await page.evaluate(() => document.documentElement.scrollWidth);
    const cardBox = await width('[data-server="wide-server"]');
    const webBox = await width('[data-server="web"]');
    console.log(`${label}: viewport ${view}, document ${page1}, card`, cardBox, "oauth card", webBox);
    expect(page1).toBeLessThanOrEqual(view);
    for (const box of [cardBox, webBox]) {
      expect(box.right).toBeLessThanOrEqual(view);
      expect(box.scroll).toBeLessThanOrEqual(box.client);
    }

    await page.getByRole("button", { name: "Add a server" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel(/^Command/).fill(long);
    await dialog.getByRole("button", { name: "Add a variable" }).click();
    await dialog.getByText("Limits and tools").click();
    const form = await width("dialog[open]");
    const body = await page.evaluate(() => {
      const d = document.querySelector("dialog[open]") as HTMLElement;
      return { scroll: d.scrollWidth, client: d.clientWidth, height: Math.round(d.getBoundingClientRect().height), viewport: innerHeight };
    });
    console.log(`${label}: dialog`, form, body);
    expect(form.right).toBeLessThanOrEqual(view);
    expect(form.left).toBeGreaterThanOrEqual(0);
    expect(body.scroll).toBeLessThanOrEqual(body.client);
  });
}
