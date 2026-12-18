import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { newConversation, say, write } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

test.beforeEach(async ({ veloce }) => {
  await veloce.install({ careful: bot("careful", "strict") });
});

const content = [...Array(60).keys()].map((i) => `line ${i + 1}`).join("\n") + "\nthe very end";

test("allow from a phone that arrives while the request waits, then undo", async ({
  veloce,
  browsers,
}) => {
  const file = join(veloce.home, "veloce-work", "notes.txt");
  const desktop = await browsers.paired(DESKTOP);
  await newConversation(desktop, "careful");
  await say(desktop, "careful", write("notes.txt", content));
  await expect(desktop.getByRole("dialog")).toContainText("the very end");

  const phone = await browsers.paired(PHONE);
  await phone.goto(new URL(desktop.url()).pathname);
  const request = phone.getByRole("dialog", { name: "Your permission is needed" });
  await expect(request).toContainText("notes.txt");
  await expect(request).toContainText("the very end");
  const allow = request.getByRole("button", { name: "Allow" });
  await expect(allow).toBeDisabled();
  await expect(allow).toBeInViewport();
  await request.getByText("the very end").scrollIntoViewIfNeeded();
  await allow.click();
  await expect(request).toBeHidden();
  await expect(desktop.getByRole("dialog")).toBeHidden();
  await expect.poll(() => existsSync(file) && readFileSync(file, "utf8")).toBe(content);
  await expect(phone.getByRole("button", { name: "Undo file changes" })).toBeVisible();

  await phone.getByRole("button", { name: "Undo file changes" }).click();
  await phone.getByRole("button", { name: "Undo changes" }).click();
  await expect(phone.getByRole("dialog", { name: "Undo finished" })).toContainText("notes.txt");
  expect(existsSync(file)).toBe(false);
});

test("deny", async ({ veloce, browsers }) => {
  const page = await browsers.paired(PHONE);
  await newConversation(page, "careful");
  await say(page, "careful", write("refused.txt", "no"));
  const request = page.getByRole("dialog", { name: "Your permission is needed" });
  await request.getByRole("button", { name: "Deny" }).click();
  await expect(request).toBeHidden();
  await expect(page.getByText("Refused", { exact: true })).toBeVisible();
  expect(existsSync(join(veloce.home, "veloce-work", "refused.txt"))).toBe(false);
  await expect(page.getByRole("button", { name: "Undo file changes" })).toBeHidden();
});

test("a request seen from the list, then stopped", async ({ browsers }) => {
  const desktop = await browsers.paired(DESKTOP);
  await newConversation(desktop, "careful");
  const phone = await browsers.paired(PHONE);
  await say(desktop, "careful", write("waiting.txt", "w"));
  // The phone stays on the list: the request still reaches it.
  const request = phone.getByRole("dialog", { name: "Your permission is needed" });
  await expect(request).toContainText("waiting.txt");
  await request.getByRole("button", { name: "Close" }).click();
  await expect(phone.getByText("Needs your OK")).toBeVisible();
  await desktop.getByRole("dialog").getByRole("button", { name: "Close" }).click();
  await desktop.getByRole("button", { name: "Stop" }).click();
  await expect(desktop.getByText("Stopped", { exact: true })).toBeVisible();
  await expect(phone.getByText("Needs your OK")).toBeHidden();
  await expect(phone.getByText(/waiting for you/)).toBeHidden();
});
