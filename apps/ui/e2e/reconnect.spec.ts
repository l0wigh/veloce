import { newConversation, say, write } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

test("the server restarts under an open conversation", async ({ veloce, browsers }) => {
  await veloce.install({ careful: bot("careful", "strict") });
  const page = await browsers.paired(PHONE);
  await newConversation(page, "careful");
  await say(page, "careful", "before");
  await expect(page.getByText("(mock) before")).toBeVisible();
  await say(page, "careful", write("lost.txt", "x"));
  await expect(page.getByRole("dialog")).toContainText("lost.txt");

  await veloce.stop();
  await expect(page.getByText("Connection lost. Trying to reconnect…")).toBeAttached();
  await veloce.start();
  await expect(page.getByText("Connection lost. Trying to reconnect…")).toBeHidden({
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
