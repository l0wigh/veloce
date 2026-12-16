import type { Page } from "@playwright/test";
import { rmSync } from "node:fs";
import { join } from "node:path";
import { newConversation, say } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

test.beforeEach(async ({ veloce }) => {
  await veloce.install({
    atlas: bot("atlas"),
    runner: bot("runner", "yolo", `["shell"]`),
  });
});

/** A paste or a drop, made in the page: a large PNG, or a file of `size` bytes. */
async function bring(page: Page, how: "paste" | "drop", name: string, size?: number) {
  await page.evaluate(
    async ({ how, name, size }) => {
      let file: File;
      if (size === undefined) {
        const canvas = document.createElement("canvas");
        [canvas.width, canvas.height] = [2000, 1000];
        const context = canvas.getContext("2d")!;
        context.fillStyle = "#c33";
        context.fillRect(100, 100, 900, 600);
        const blob = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!)));
        file = new File([blob], name, { type: "image/png" });
      } else {
        file = new File([new Uint8Array(size).fill(97)], name, { type: "text/plain" });
      }
      const data = new DataTransfer();
      data.items.add(file);
      const target = document.querySelector("textarea")!;
      const init = { bubbles: true, cancelable: true };
      if (how === "paste") {
        target.dispatchEvent(new ClipboardEvent("paste", { ...init, clipboardData: data }));
      } else {
        const zone = document.querySelector(".zone")!;
        zone.dispatchEvent(new DragEvent("dragover", { ...init, dataTransfer: data }));
        await new Promise((done) => setTimeout(done, 100));
        if (!zone.querySelector(".drop")) throw new Error("no drop indicator");
        zone.dispatchEvent(new DragEvent("drop", { ...init, dataTransfer: data }));
      }
    },
    { how, name, size },
  );
}

const chips = (page: Page) => page.locator("form").getByRole("list", { name: "Attached files" });
const thread = (page: Page) => page.locator(".scroll");

for (const [device, options] of [["phone", PHONE], ["desktop", DESKTOP]] as const) {
  test(`paste an image, send it alone, reload (${device})`, async ({ browsers }) => {
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    const other = await browsers.paired(DESKTOP);
    await other.goto(new URL(page.url()).pathname);
    await expect(other.getByText("Ready to help")).toBeVisible();

    await bring(page, "paste", "image.png");
    await expect(chips(page).locator("img")).toBeVisible();
    await page.getByRole("button", { name: "Send" }).click();
    await expect(chips(page)).toHaveCount(0);

    for (const window of [page, other]) {
      const image = thread(window).getByRole("img", { name: /^image\./ });
      await expect(image).toBeVisible();
      // Reduced before the upload.
      await expect.poll(() => image.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(1568);
    }
    await page.reload();
    const open = thread(page).getByRole("button", { name: /^Enlarge image\./ });
    await expect(open.locator("img")).toBeVisible();
    await open.click();
    await expect(page.getByRole("dialog").getByRole("img")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog")).toHaveCount(0);
    await expect(open).toBeFocused();
  });
}

test("drop and choose files, remove one, lose them", async ({ browsers, veloce }) => {
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");

  await bring(page, "drop", "my notes.txt", 2000);
  await bring(page, "drop", "unwanted.txt", 10);
  await expect(chips(page).getByRole("listitem")).toHaveCount(2);
  await page.getByRole("button", { name: "Remove unwanted.txt" }).click();
  await expect(chips(page).getByRole("listitem")).toHaveCount(1);

  // Refused before anything is sent, and Send waits until it is removed.
  await bring(page, "drop", "huge.bin", 100 * 1024 * 1024 + 1);
  await expect(chips(page).getByText("Too large (100 MB at most)")).toBeVisible();
  await expect(page.getByRole("button", { name: "Send" })).toBeDisabled();
  await page.getByRole("button", { name: "Remove huge.bin" }).click();

  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Attach files" }).click();
  await (await chooser).setFiles({
    name: "data.csv",
    mimeType: "text/csv",
    buffer: Buffer.from("a,b\n"),
  });
  await bring(page, "paste", "image.png");
  await expect(chips(page).locator("img")).toBeVisible();
  await say(page, "atlas", "read these");

  // The bot's reply echoes what the model read: only the user's side is looked at.
  const sent = thread(page).getByRole("list", { name: "Attached files" });
  await expect(thread(page).getByText("(mock)")).toBeVisible();
  await expect(sent.getByText("my notes.txt")).toBeVisible();
  await expect(sent.getByText("2 kB")).toBeVisible();
  await expect(sent.getByText("unwanted.txt")).toHaveCount(0);
  await page.reload();
  // The history keeps the name of the copy the bot reads.
  await expect(sent.getByText("my_notes.txt")).toBeVisible();
  await expect(sent.getByText("data.csv")).toBeVisible();
  await expect(sent.getByRole("img", { name: /^image\./ })).toBeVisible();
  await expect(thread(page).locator(".user")).toHaveText("read these");

  rmSync(join(veloce.root, "cache"), { recursive: true, force: true });
  await page.reload();
  await expect(thread(page).getByText("Missing file")).toHaveCount(3);
});

test("a file sent while the bot works", async ({ browsers }) => {
  const page = await browsers.paired(PHONE);
  await newConversation(page, "runner");
  await say(page, "runner", '!call shell {"command":"sleep 4"}');
  await expect(page.getByText("In progress")).toBeVisible();
  await bring(page, "paste", "image.png");
  await expect(chips(page).locator("img")).toBeVisible();
  // On a phone, a long name stays inside the card and the buttons on one line.
  await bring(page, "drop", `${"a-very-long-report-name-".repeat(6)}.txt`, 2000);
  const long = page.getByRole("button", { name: /^Remove a-very-long/ });
  const attach = (await page.getByRole("button", { name: "Attach files" }).boundingBox())!;
  const send = (await page.getByRole("button", { name: "Send" }).boundingBox())!;
  const remove = (await long.boundingBox())!;
  for (const box of [attach, send, remove]) expect(box.x + box.width).toBeLessThanOrEqual(390);
  expect(Math.abs(attach.y - send.y)).toBeLessThan(2);
  await long.click();
  await page.getByRole("button", { name: "Send" }).click();
  const image = thread(page).getByRole("img", { name: /^image\./ });
  await expect(image).toBeVisible();
  await expect(page.getByRole("button", { name: "Send" })).toBeVisible();
  await expect(page.getByText("Working…")).toHaveCount(0);
  await page.reload();
  await expect(image).toBeVisible();
});
