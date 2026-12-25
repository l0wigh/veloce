import { newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

test.beforeEach(async ({ veloce }) => {
  await veloce.install({
    atlas: bot("atlas"),
    runner: bot("runner", "yolo", `["shell"]`),
  });
});

for (const [name, device] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`create, stream, think, rename, delete (${name})`, async ({ browsers }) => {
    const page = await browsers.paired(device);
    await page.getByRole("button", { name: "Start my first conversation" }).click();
    await page.getByRole("radio", { name: "atlas" }).check({ force: true });
    await page.getByRole("button", { name: "Start the conversation" }).click();
    await expect(page.getByText("Ready to help")).toBeVisible();

    await say(page, "atlas", "hello world");
    await expect(page.getByText("(mock) hello world")).toBeVisible();
    // Named after its first message.
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("hello world");

    await page.getByRole("button", { name: /^Thinking:/ }).click();
    await page.getByRole("option", { name: "Deep" }).click();
    await say(page, "atlas", "!think weighing both options");
    await expect(page.getByText("(mock) done")).toBeVisible();
    await page.getByRole("button", { name: "1 action", exact: true }).click();
    const thought = page.locator(".cartouche", { hasText: "Thinking" });
    await thought.getByRole("button").click();
    await expect(thought.locator(".drawer")).toContainText("weighing both options");

    await say(page, "atlas", "!fail the model is on holiday");
    await expect(page.getByText("the model is on holiday")).toHaveCount(2);

    await page.reload();
    await expect(page.getByText("(mock) hello world")).toBeVisible();
    await expect(page.getByRole("button", { name: "Thinking: Deep" })).toBeVisible();

    await page.goto("/");
    await page.getByRole("button", { name: /^Rename/ }).click();
    await page.getByRole("dialog").getByLabel("Name").fill("Holiday plans");
    await page.getByRole("dialog").getByRole("button", { name: "Save" }).click();
    await expect(page.getByRole("main").getByText("Holiday plans")).toBeVisible();

    await page.getByRole("button", { name: "Delete: Holiday plans" }).click();
    await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
    await expect(page.getByText("No conversation yet")).toBeVisible();
  });
}

test("stop a running command", async ({ browsers }) => {
  const page = await browsers.paired(PHONE);
  await newConversation(page, "runner");
  await say(page, "runner", '!call shell {"command":"sleep 30"}');
  await expect(page.getByText("Working…")).toBeVisible();
  await expect(page.locator(".steps[aria-busy='true']")).toBeVisible();
  await page.getByRole("button", { name: "Stop" }).click();
  await expect(page.getByText("Stopped", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
  await say(page, "runner", "still there?");
  await expect(page.getByText("(mock) still there?")).toBeVisible();
});

test("two devices follow the same conversation", async ({ browsers }) => {
  const desktop = await browsers.paired(DESKTOP);
  await newConversation(desktop, "atlas");
  const phone = await browsers.paired(PHONE);
  await phone.goto(new URL(desktop.url()).pathname);
  await expect(phone.getByText("Ready to help")).toBeVisible();
  await say(desktop, "atlas", "seen everywhere");
  await expect(phone.getByText("(mock) seen everywhere")).toBeVisible();
});

for (const [name, device] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`name a conversation when it is created (${name})`, async ({ browsers }) => {
    const page = await browsers.paired(device);
    await page.goto("/new");
    await page.getByLabel("Name").fill("Weekly plan");
    await page.getByRole("radio", { name: "atlas" }).check({ force: true });
    await page.getByRole("button", { name: "Start the conversation" }).click();
    await expect(page).toHaveURL(/\/c\/\d+$/);
    await say(page, "atlas", "first message");
    await expect(page.getByText("(mock) first message")).toBeVisible();
    // A name given is kept: the first message does not replace it.
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Weekly plan");
    // No renaming in the chat bar: it is done from the list.
    await expect(page.getByRole("button", { name: "Rename this conversation" })).toHaveCount(0);

    await page.goto("/");
    await expect(page.getByRole("main").getByText("Weekly plan")).toBeVisible();
  });
}

test("a message sent while a command runs is read by that reply", async ({ browsers }) => {
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "runner");
  await say(page, "runner", '!call shell {"command":"sleep 3"}');
  await expect(page.locator(".steps[aria-busy='true']")).toBeVisible();
  await say(page, "runner", "and this too");
  await expect(page.getByText("and this too", { exact: true })).toBeVisible();
  await expect(page.getByText("(mock) and this too")).toBeVisible();
  await page.reload();
  await expect(page.getByText("and this too", { exact: true })).toBeVisible();
  await expect(page.getByText("(mock) and this too")).toBeVisible();
});
