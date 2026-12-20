import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { newConversation, say } from "./helpers";
import { png } from "./png";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const show = (path: string, caption: string) => `!call show_image ${JSON.stringify({ path, caption })}`;

for (const [device, options] of [["desktop", DESKTOP], ["phone", PHONE]] as const) {
  test(`the viewer zooms, steps and gives the focus back (${device})`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas", "yolo", `["read"]`) });
    const folder = join(veloce.home, "veloce-work");
    mkdirSync(folder, { recursive: true });
    writeFileSync(join(folder, "a.png"), png(800, 400));
    writeFileSync(join(folder, "b.png"), png(400, 800));
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    await say(page, "atlas", show("a.png", "First"));
    await say(page, "atlas", show("b.png", "Second"));
    const thread = page.url();

    const thumb = page.getByRole("button", { name: "Enlarge a.png" });
    await thumb.click();
    const viewer = page.getByRole("dialog");
    const image = viewer.getByRole("img");
    await expect(image).toBeVisible();
    await expect(viewer.getByRole("status")).toHaveText("100 %");
    await expect(viewer.getByText("1/2")).toBeVisible();

    // A double click (or tap) enlarges, and again brings it back.
    await image.dblclick();
    await expect(viewer.getByRole("status")).toHaveText("250 %");
    await expect(image).toHaveCSS("transform", /matrix\(2\.5/);
    await image.dblclick();
    await expect(viewer.getByRole("status")).toHaveText("100 %");

    if (device === "desktop") {
      await image.hover();
      await page.mouse.wheel(0, -300);
      await expect(viewer.getByRole("status")).not.toHaveText("100 %");
      await page.keyboard.press("0");
      await expect(viewer.getByRole("status")).toHaveText("100 %");
    }

    // The next image of the conversation, and the page is not left.
    await page.keyboard.press("ArrowRight");
    await expect(viewer.getByText("Second")).toBeVisible();
    await expect(viewer.getByText("2/2")).toBeVisible();

    // The Back key closes the viewer, not the conversation.
    await page.goBack();
    await expect(viewer).toBeHidden();
    expect(page.url()).toBe(thread);
    await expect(page.getByRole("button", { name: "Enlarge b.png" })).toBeFocused();

    // Escape closes it too, and the history stays as it was.
    await thumb.click();
    await expect(viewer).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(viewer).toBeHidden();
    expect(page.url()).toBe(thread);
    await expect(thumb).toBeFocused();
  });
}
