// The update button and its window. The server under test is no service and
// has no release source: the `update.*` methods are answered here.
import type { Page, WebSocketRoute } from "@playwright/test";
import { newConversation, say, write } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

interface Server {
  status: Record<string, unknown>;
  version: string | null;
  asked: unknown[];
  /** The params of each `update.check`. */
  checks: unknown[];
  socket: WebSocketRoute | undefined;
  tell(change: Record<string, unknown>): void;
}

async function fake(page: Page): Promise<Server> {
  const state: Server = {
    status: { state: "available", current: "1.0.0", offered: "9.0.0", how: "service" },
    version: null,
    asked: [],
    checks: [],
    socket: undefined,
    tell(change) {
      this.status = { ...this.status, ...change };
      const message = { jsonrpc: "2.0", method: "update", params: this.status };
      this.socket?.send(JSON.stringify(message));
    },
  };
  await page.context().routeWebSocket(/\/ws$/, (ws) => {
    state.socket = ws;
    const server = ws.connectToServer();
    let hello = 0;
    ws.onMessage((raw) => {
      const { id, method, params } = JSON.parse(String(raw));
      if (method === "server.hello") hello = id;
      if (!method.startsWith("update.")) return server.send(raw);
      const reply = (result: unknown) => ws.send(JSON.stringify({ jsonrpc: "2.0", id, result }));
      if (method === "update.status") return reply(state.status);
      if (method === "update.check") {
        state.checks.push(params ?? {});
        return reply(state.status);
      }
      state.asked.push(params.when ?? method);
      const waiting = method === "update.install" && params.when === "idle";
      const next = method === "update.cancel" ? "available" : waiting ? "waiting" : "installing";
      state.status = { ...state.status, state: next, error: null };
      reply(method === "update.cancel" ? state.status : { status: state.status, busy: [] });
    });
    server.onMessage((raw) => {
      const message = JSON.parse(String(raw));
      if (message.id === hello && state.version) message.result.version = state.version;
      ws.send(JSON.stringify(message));
    });
  });
  return state;
}

for (const [name, size] of [
  ["desktop", DESKTOP],
  ["phone", PHONE],
] as const) {
  test(`${name}: waits for the bots, and loads the new version once`, async ({
    veloce,
    browsers,
  }) => {
    await veloce.install({ coder: bot("coder", "strict") });
    const page = await browsers.open(size);
    const server = await fake(page);
    await page.goto(await veloce.openLink());
    const button = page.getByRole("button", { name: "Update", exact: true });
    const dialog = page.getByRole("dialog", { name: "Update Veloce" });

    // One button, where this size has room for it.
    await expect(button).toBeVisible();
    await button.click();
    await expect(dialog).toContainText("Version 1.0.0 → 9.0.0");
    await expect(dialog.getByRole("button", { name: "Update now" })).toBeVisible();
    await dialog.getByRole("button", { name: "Close" }).click();

    await newConversation(page, "coder");
    await say(page, "coder", write("a.txt", "a"));
    await expect(page.getByRole("dialog")).toBeVisible();
    await page.keyboard.press("Escape");
    const chat = new URL(page.url()).pathname;
    // Within the application: a load would bring the permission window back.
    if (name === "phone") await page.getByRole("link", { name: "Back" }).click();
    await button.click();
    await expect(dialog).toContainText("Bots are working:");
    await expect(dialog.getByRole("listitem")).toContainText("coder");
    await dialog.getByRole("button", { name: "Install when all bots are done" }).click();
    await expect(dialog).toContainText("once all bots are done");
    await page.screenshot({ path: `test-results/update-${name}-waiting.png` });
    await dialog.getByRole("button", { name: "Cancel" }).click();
    expect(server.asked).toEqual(["idle", "update.cancel"]);

    server.tell({ state: "failed", error: "version 9.0.0 did not start" });
    await expect(dialog.getByRole("alert")).toContainText("did not start");
    await expect(dialog.getByRole("button", { name: "Retry" })).toBeVisible();
    server.tell({ how: "manual", state: "available" });
    await expect(dialog.locator("code")).toHaveText("veloce update");
    await page.screenshot({ path: `test-results/update-${name}-manual.png` });
    server.tell({ how: "service", state: "restarting" });
    await expect(dialog.getByRole("status")).toContainText("Restarting Veloce");
    await dialog.getByRole("button", { name: "Close" }).click();

    // Half a message, then the server comes back as another version.
    await page.goto(chat);
    const box = page.getByRole("textbox", { name: "Message coder" });
    // The request still waits: its window covers the message box.
    const asked = page.getByRole("dialog", { name: "Your permission is needed" });
    await expect(asked).toBeVisible();
    await asked.getByRole("button", { name: "Close" }).click();
    await expect(asked).toBeHidden();
    await box.fill("half a sentence");
    await expect(box).toHaveValue("half a sentence");
    let loads = 0;
    page.on("load", () => loads++);
    server.version = "9.0.0";
    server.status = { state: "idle", current: "9.0.0", offered: null, how: "manual" };
    await server.socket!.close();
    await expect.poll(() => loads).toBe(1);
    await expect(box).toHaveValue("half a sentence");
    await page.waitForTimeout(3000);
    expect(loads).toBe(1);
    await expect(button).toHaveCount(0);
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
    ).toBe(true);
  });
}

test("the page looks quietly for a release, and Settings looks on demand", async ({ veloce, browsers }) => {
  await veloce.install({ coder: bot("coder", "strict") });
  const page = await browsers.open(DESKTOP);
  const server = await fake(page);
  server.status = { state: "idle", current: "1.0.0", offered: null, how: "service" };
  await page.goto(await veloce.openLink());
  await expect.poll(() => server.checks).toEqual([{ quiet: true }]);
  await expect(page.getByRole("button", { name: "Update", exact: true })).toHaveCount(0);

  await page.goto("/settings/application");
  const look = page.getByRole("button", { name: "Check for updates" });
  await look.click();
  await expect(page.getByRole("status").filter({ hasText: "Up to date (1.0.0)." })).toBeVisible();
  expect(server.checks.at(-1)).toEqual({});

  // A release came out: the answer says so, and the update button shows by itself.
  server.status = { state: "available", current: "1.0.0", offered: "9.0.0", how: "service" };
  await look.click();
  await expect(page.getByText("Version 9.0.0 is available.")).toBeVisible();
  await expect(page.getByRole("button", { name: "Update", exact: true })).toBeVisible();
});
