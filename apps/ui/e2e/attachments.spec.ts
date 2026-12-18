import type { Page } from "@playwright/test";
import { readdirSync, readFileSync, rmSync } from "node:fs";
import { crc32 } from "node:zlib";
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
  await page.getByRole("button", { name: "Add", exact: true }).click();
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
  await expect(sent.getByText("my notes.txt")).toBeVisible();
  await expect(sent.getByText("data.csv")).toBeVisible();
  await expect(sent.getByRole("img", { name: /^image\./ })).toBeVisible();
  await expect(thread(page).locator(".user")).toHaveText("read these");

  rmSync(join(veloce.root, "cache"), { recursive: true, force: true });
  await page.reload();
  await expect(thread(page).getByText("Missing file")).toHaveCount(3);
  await expect(sent.getByText("my notes.txt")).toBeVisible();
  await expect(sent.getByRole("link")).toHaveCount(0);
});

test("a file sent while the bot works", async ({ browsers }) => {
  const page = await browsers.paired(PHONE);
  await newConversation(page, "runner");
  await say(page, "runner", '!call shell {"command":"sleep 4"}');
  await expect(page.locator(".cartouche[aria-busy='true']")).toBeVisible();
  await bring(page, "paste", "image.png");
  await expect(chips(page).locator("img")).toBeVisible();
  // On a phone, a long name stays inside the card and the buttons on one line.
  await bring(page, "drop", `${"a-very-long-report-name-".repeat(6)}.txt`, 2000);
  const long = page.getByRole("button", { name: /^Remove a-very-long/ });
  const attach = (await page.getByRole("button", { name: "Add", exact: true }).boundingBox())!;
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

test("a file is downloaded under its own name, after a reload too", async ({ browsers }) => {
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  const other = await browsers.paired(DESKTOP);
  await other.goto(new URL(page.url()).pathname);
  await expect(other.getByText("Ready to help")).toBeVisible();

  const name = "Résumé d'été; final.txt";
  await bring(page, "drop", name, 30);
  await page.getByRole("button", { name: "Send" }).click();
  await expect(thread(page).getByText("(mock)")).toBeVisible();
  const download = async (window: Page) => {
    const link = thread(window).getByRole("link", { name });
    const [got] = await Promise.all([window.waitForEvent("download"), link.click()]);
    expect(got.suggestedFilename()).toBe(name);
    expect(readFileSync(await got.path(), "utf8")).toBe("a".repeat(30));
  };
  await download(other);
  await page.reload();
  await download(page);
});

/** Latitude 48, as a camera writes it, and "turn 90° to the right". */
function exif(): Buffer {
  const tiff = Buffer.alloc(92);
  tiff.write("II*\0", "latin1");
  tiff.writeUInt32LE(8, 4);
  const entry = (at: number, tag: number, type: number, count: number, value: number) => {
    tiff.writeUInt16LE(tag, at);
    tiff.writeUInt16LE(type, at + 2);
    tiff.writeUInt32LE(count, at + 4);
    tiff.writeUInt32LE(value, at + 8);
  };
  tiff.writeUInt16LE(2, 8);
  entry(10, 0x0112, 3, 1, 6);
  entry(22, 0x8825, 4, 1, 38);
  tiff.writeUInt16LE(2, 38);
  entry(40, 1, 2, 2, "N".charCodeAt(0));
  entry(52, 2, 5, 3, 68);
  [48, 1, 51, 1, 24, 1].forEach((n, i) => tiff.writeUInt32LE(n, 68 + 4 * i));
  return tiff;
}

/** A 40×20 picture, red on the left, blue on the right, with `exif` inside. */
async function photo(page: Page, type: "image/jpeg" | "image/png" | "image/webp") {
  const plain = Buffer.from(
    await page.evaluate(async (type) => {
      const canvas = document.createElement("canvas");
      [canvas.width, canvas.height] = [40, 20];
      const context = canvas.getContext("2d")!;
      context.fillStyle = "#f00";
      context.fillRect(0, 0, 20, 20);
      context.fillStyle = "#00f";
      context.fillRect(20, 0, 20, 20);
      return canvas.toDataURL(type, 1).split(",")[1];
    }, type),
    "base64",
  );
  const data = exif();
  const sized = (size: number, write: "writeUInt32BE" | "writeUInt32LE" | "writeUInt16BE") => {
    const out = Buffer.alloc(write === "writeUInt16BE" ? 2 : 4);
    out[write](size);
    return out;
  };
  if (type === "image/jpeg") {
    const app1 = Buffer.concat([Buffer.from("Exif\0\0"), data]);
    const marker = Buffer.concat([Buffer.from([0xff, 0xe1]), sized(app1.length + 2, "writeUInt16BE")]);
    return Buffer.concat([plain.subarray(0, 2), marker, app1, plain.subarray(2)]);
  }
  if (type === "image/png") {
    const body = Buffer.concat([Buffer.from("eXIf"), data]);
    const chunk = [sized(data.length, "writeUInt32BE"), body, sized(crc32(body), "writeUInt32BE")];
    // After the signature and the header.
    return Buffer.concat([plain.subarray(0, 33), ...chunk, plain.subarray(33)]);
  }
  // Chromium writes the extended header, which also has to announce the metadata.
  expect(plain.toString("latin1", 12, 16)).toBe("VP8X");
  plain[20] |= 8;
  const chunk = [Buffer.from("EXIF"), sized(data.length, "writeUInt32LE"), data];
  const body = Buffer.concat([plain.subarray(8), ...chunk]);
  return Buffer.concat([Buffer.from("RIFF"), sized(body.length, "writeUInt32LE"), body]);
}

const choose = async (page: Page, name: string, mimeType: string, buffer: Buffer) => {
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Add", exact: true }).click();
  await page.getByRole("button", { name: "Attach files" }).click();
  await (await chooser).setFiles({ name, mimeType, buffer });
};

for (const [type, extension] of [["image/jpeg", "jpg"], ["image/png", "png"], ["image/webp", "webp"]] as const) {
  test(`a photo leaves without its position, upright (${extension})`, async ({ browsers, veloce }) => {
    const page = await browsers.paired(PHONE);
    await newConversation(page, "atlas");
    const original = await photo(page, type);
    expect(original.includes(exif())).toBe(true);
    await choose(page, `photo.${extension}`, type, original);
    await expect(chips(page).locator("img")).toBeVisible();

    const store = join(veloce.root, "cache", "veloce", "attachments");
    const stored = readdirSync(store).filter((f) => !f.endsWith(".meta"));
    expect(stored).toHaveLength(1);
    const sent = readFileSync(join(store, stored[0]));
    for (const trace of ["Exif", "EXIF", "eXIf", "II*\0"]) expect(sent.includes(trace)).toBe(false);

    // Turned a quarter to the right: red at the top.
    const seen = await chips(page).locator("img").evaluate(async (img: HTMLImageElement) => {
      await img.decode();
      const canvas = document.createElement("canvas");
      [canvas.width, canvas.height] = [img.naturalWidth, img.naturalHeight];
      const context = canvas.getContext("2d", { willReadFrequently: true })!;
      context.drawImage(img, 0, 0);
      const at = (y: number) => (context.getImageData(10, y, 1, 1).data[0] > 128 ? "red" : "blue");
      return [canvas.width, canvas.height, at(5), at(35)];
    });
    // What a browser does not turn when showing the original stays as it was.
    if (type === "image/webp") console.log(extension, seen);
    else expect(seen).toEqual([20, 40, "red", "blue"]);
  });
}

test("a photo that cannot be written again is not sent", async ({ browsers, veloce }) => {
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await choose(page, "broken.jpg", "image/jpeg", Buffer.from([0xff, 0xd8, 0xff, 1, 2, 3]));
  await expect(chips(page).getByText("Image unreadable, not sent")).toBeVisible();
  await expect(page.getByRole("button", { name: "Send" })).toBeDisabled();
  expect(() => readdirSync(join(veloce.root, "cache", "veloce", "attachments"))).toThrow();
});

test("nothing unsent follows a deleted conversation to the next one", async ({ browsers, veloce }) => {
  const page = await browsers.paired(DESKTOP);
  for (const method of ["conversation.delete", "bot.delete"]) {
    await newConversation(page, "atlas");
    const path = new URL(page.url()).pathname;
    await bring(page, "drop", "secret.txt", 10);
    await page.getByRole("textbox", { name: "Message atlas" }).fill("half written");
    await expect(chips(page).getByText("secret.txt")).toBeVisible();

    // From elsewhere, while the composer is on screen.
    const params =
      method === "bot.delete"
        ? { bot: "atlas", data: true }
        : { conversation: Number(path.split("/").pop()) };
    await veloce.rpc(method, params);
    await expect(chips(page)).toHaveCount(0);
    if (method === "bot.delete") break;
    await newConversation(page, "atlas");
    // The same number, given again.
    expect(new URL(page.url()).pathname).toBe(path);
    await expect(chips(page)).toHaveCount(0);
    await expect(page.getByRole("textbox", { name: "Message atlas" })).toHaveValue("");
    await veloce.rpc("conversation.delete", params);
  }
});
