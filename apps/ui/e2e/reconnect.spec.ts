import { look, newConversation, say, write } from "./helpers";
import type { WebSocketRoute } from "@playwright/test";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

test("the server restarts under an open conversation", async ({ veloce, browsers }) => {
  await veloce.install({ careful: bot("careful", "strict") });
  const page = await browsers.paired(PHONE);
  await newConversation(page, "careful");
  await say(page, "careful", "before");
  await expect(page.getByText("(mock) before")).toBeVisible();
  await say(page, "careful", write("lost.txt", "x"));
  await expect(await look(page)).toContainText("lost.txt");

  await veloce.stop();
  await expect(page.getByText("Offline", { exact: true })).toBeAttached();
  await veloce.start();
  await expect(page.getByText("Offline", { exact: true })).toBeHidden({
    timeout: 20_000,
  });
  // The request died with the server: nothing left to answer.
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByText("(mock) before")).toBeVisible();
  await say(page, "careful", "after");
  await expect(page.getByText("(mock) after")).toBeVisible();
});

test("a server that is down when the page loads", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await page.evaluate(() => navigator.serviceWorker.ready);
  await veloce.stop();
  // The service worker gives the page, which says what is wrong.
  await page.reload();
  await expect(page.getByText("Veloce cannot be reached. Trying again…")).toBeVisible();
  await veloce.start();
  await expect(page.getByRole("navigation")).toBeAttached({ timeout: 20_000 });
});

test("the connection drops while a request waits", async ({ veloce, browsers }) => {
  await veloce.install({ careful: bot("careful", "strict") });
  const page = await browsers.paired(PHONE);
  // Stands between the page and the server, to cut the line at will.
  let line: WebSocketRoute | undefined;
  let replayed = 0;
  await page.routeWebSocket(/\/ws$/, (ws) => {
    line = ws;
    const server = ws.connectToServer();
    server.onMessage((message) => {
      if (String(message).includes('"permission_asked"')) replayed += 1;
      ws.send(message);
    });
  });
  await page.reload();
  await newConversation(page, "careful");
  await say(page, "careful", write("kept.txt", "x"));
  const request = await look(page);
  await expect(request).toContainText("kept.txt");

  const drop = async () => {
    const before = replayed;
    await line!.close();
    await expect.poll(() => replayed, { timeout: 20_000 }).toBeGreaterThan(before);
  };
  await drop();
  await expect(request).toContainText("kept.txt");

  // Closed, it is a toast again; put away, the replay leaves it so.
  const approval = page.getByRole("button", { name: "Review the pending approvals" });
  const toast = page.getByRole("group", { name: "Your permission is needed" });
  await request.getByRole("button", { name: "Close" }).click();
  await expect(toast).toBeVisible();
  await toast.getByRole("button", { name: "Put away without answering" }).click();
  await drop();
  await expect(approval).toBeVisible();
  await expect(request).toBeHidden();
  await expect(toast).toBeHidden();

  // Asked back, it is shown again after the next cut.
  await approval.click();
  await expect(request).toBeVisible();
  await drop();
  await request.getByRole("button", { name: "Allow" }).click();
  await expect(request).toBeHidden();
  await expect(page.getByRole("button", { name: "Undo file changes" })).toBeVisible();
});
