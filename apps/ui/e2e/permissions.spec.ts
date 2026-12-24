import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { look, newConversation, say, write } from "./helpers";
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
  await expect(await look(desktop)).toContainText("the very end");

  const phone = await browsers.paired(PHONE);
  await phone.goto(new URL(desktop.url()).pathname);
  const request = await look(phone);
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
  const request = await look(page);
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
  const request = await look(phone);
  await expect(request).toContainText("waiting.txt");
  await request.getByRole("button", { name: "Close" }).click();
  await expect(phone.getByText("Needs your OK")).toBeVisible();
  await desktop.getByRole("button", { name: "Stop" }).click();
  await expect(desktop.getByText("Stopped", { exact: true })).toBeVisible();
  await expect(phone.getByText("Needs your OK")).toBeHidden();
  await expect(phone.getByText(/waiting for you/)).toBeHidden();
});

for (const [device, options] of [["desktop", DESKTOP], ["phone", PHONE]] as const) {
  test(`${device}: a request only shows a toast, which leaves the other conversations alone`, async ({
    veloce,
    browsers,
  }) => {
    const page = await browsers.paired(options);
    const toast = page.getByRole("group", { name: "Your permission is needed" });
    const window = page.getByRole("dialog", { name: "Your permission is needed" });
    const other = await browsers.paired(DESKTOP);
    await newConversation(page, "careful");
    await say(page, "careful", "hello");
    await expect(page.getByText("(mock) hello")).toBeVisible();
    const top = () => page.locator(".user").first().evaluate((e) => e.getBoundingClientRect().top);
    const before = await top();

    // It arrives while the user types elsewhere: the box keeps the focus and the text.
    const box = page.getByRole("textbox", { name: "Message careful" });
    await box.click();
    await page.keyboard.type("half a ");
    await newConversation(other, "careful");
    await say(other, "careful", write("first.txt", "1"));
    await expect(toast).toContainText("careful wants to:");
    await expect(toast).toContainText("first.txt");
    await expect(toast).toContainText(/\d:\d\d/);
    await page.keyboard.type("sentence");
    await expect(box).toBeFocused();
    await expect(box).toHaveValue("half a sentence");
    await expect(window).toHaveCount(0);

    // Under the island, above the thread, inside the screen; the thread starts below it.
    const area = (await toast.boundingBox())!;
    const header = (await page.locator("header").first().boundingBox())!;
    expect(area.y).toBeGreaterThanOrEqual(header.y + header.height);
    expect(area.y + area.height).toBeLessThan((await box.boundingBox())!.y);
    expect(area.x).toBeGreaterThanOrEqual(0);
    expect(area.x + area.width).toBeLessThanOrEqual(options.viewport!.width);
    const message = (await page.locator(".user").first().boundingBox())!;
    expect(message.y).toBeGreaterThanOrEqual(area.y + area.height);
    for (const theme of ["nocturne", "daylight"]) {
      await page.evaluate((t) => (document.documentElement.dataset.theme = t), theme);
      await page.waitForTimeout(300);
      await page.screenshot({ path: `test-results/toast-${device}-${theme}.png` });
    }

    // The eye opens it; closed without an answer, the toast is still there.
    await look(page);
    await expect(window).toContainText("first.txt");
    await window.getByRole("button", { name: "Close" }).click();
    await expect(window).toHaveCount(0);
    await expect(toast).toBeVisible();

    // Put away, the thread is back in its place.
    // The cross answers nothing; the pill of the other pages leads back to it.
    await toast.getByRole("button", { name: "Put away without answering" }).click();
    await expect(toast).toHaveCount(0);
    expect(Math.abs((await top()) - before)).toBeLessThan(1);
    await expect(other.getByRole("group", { name: "Your permission is needed" })).toBeVisible();
    expect(existsSync(join(veloce.home, "veloce-work", "first.txt"))).toBe(false);
    if (device === "phone") await page.getByRole("link", { name: "Back" }).click();
    else await page.locator('nav a[href="/bots"]').click();
    await expect(page.getByText("1 request is waiting for you")).toBeVisible();

    // A new request brings the toast back, on that one.
    const third = await browsers.paired(DESKTOP);
    await newConversation(third, "careful");
    await say(third, "careful", write("second.txt", "2"));
    await expect(toast).toContainText("second.txt");
    await expect(toast).toContainText("+1");
    await expect(page.getByText(/waiting for you/)).toHaveCount(0);
    await look(page);
    await expect(window).toContainText("second.txt");
    await window.getByRole("button", { name: "Close" }).click();

    // From its conversation, the key opens the request of this one, not the toast's.
    await third.getByRole("button", { name: "Review the pending approvals" }).click();
    const asked = third.getByRole("dialog", { name: "Your permission is needed" });
    await expect(asked).toContainText("second.txt");
    await asked.getByRole("button", { name: "Close" }).click();
    await third.getByRole("button", { name: "Review the request", exact: true }).click();
    await expect(asked).toContainText("second.txt");

    // Answered on another device, it leaves by itself.
    await asked.getByRole("button", { name: "Deny" }).click();
    await expect(toast).toContainText("first.txt");
    await expect(toast).not.toContainText("+1");
    await (await look(other)).getByRole("button", { name: "Deny" }).click();
    await expect(toast).toHaveCount(0);
  });
}

test("a toast does not move a long thread read midway", async ({ browsers }) => {
  const page = await browsers.paired(PHONE);
  await newConversation(page, "careful");
  await say(page, "careful", [...Array(80).keys()].map((i) => `line ${i}`).join("\n\n"));
  await expect(page.getByText("(mock) line 0")).toBeAttached();
  const scroll = page.locator(".zone .scroll");
  await scroll.evaluate((e) => (e.scrollTop = e.scrollHeight / 2));
  await page.waitForTimeout(400);
  const top = () => page.locator(".turn, .user").last().evaluate((e) => e.getBoundingClientRect().top);
  const before = await top();
  const other = await browsers.paired(DESKTOP);
  await newConversation(other, "careful");
  await say(other, "careful", write("a.txt", "a"));
  await expect(page.getByRole("group", { name: "Your permission is needed" })).toBeVisible();
  await page.waitForTimeout(400);
  expect(Math.abs((await top()) - before)).toBeLessThan(2);
  await page.getByRole("button", { name: "Put away without answering" }).click();
  await page.waitForTimeout(400);
  expect(Math.abs((await top()) - before)).toBeLessThan(2);
});
