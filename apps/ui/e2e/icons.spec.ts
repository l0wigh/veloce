// The sidebar (open and folded) draws the same 16×16 pixel icons as the mobile dock;
// the prompt's expand key is ⤢ then ⤡. Crisp, whole pixels, the colour of the text.
import type { Page } from "@playwright/test";
import { newConversation } from "./helpers";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const THEMES = ["nocturne", "daylight"] as const;
const theme = (page: Page, name: (typeof THEMES)[number]) =>
  page.evaluate((t) => (document.documentElement.dataset.theme = t), name);

type Rects = string[][];
/** The rects of every icon under `selector`, as "x,y,w,h". */
const rects = (page: Page, selector: string): Promise<Rects> =>
  page.evaluate(
    (s) =>
      [...document.querySelectorAll(s)].map((svg) =>
        [...svg.querySelectorAll("rect")].map((r) =>
          ["x", "y", "width", "height"].map((a) => r.getAttribute(a)).join(","),
        ),
      ),
    selector,
  );

/** Geometry and colours of each tab: icon, label, link. */
const tabs = (page: Page) =>
  page.evaluate(() =>
    [...document.querySelectorAll("nav ul li a")].map((a) => {
      const svg = a.querySelector("svg")!;
      const label = a.querySelector(".label")!;
      const r = (e: Element) => e.getBoundingClientRect();
      const [ar, sr, lr] = [r(a), r(svg), r(label)];
      return {
        svg: { x: sr.x, y: sr.y, w: sr.width, h: sr.height, cx: sr.x + sr.width / 2, cy: sr.y + sr.height / 2 },
        link: { cx: ar.x + ar.width / 2, cy: ar.y + ar.height / 2 },
        label: { cy: lr.y + lr.height / 2, visible: lr.width > 0 && getComputedStyle(label).display !== "none" },
        shape: getComputedStyle(svg).shapeRendering,
        paths: svg.querySelectorAll("path").length,
        fills: [...svg.querySelectorAll("rect")].map((x) => getComputedStyle(x).fill),
        iconColor: getComputedStyle(svg).color,
        linkColor: getComputedStyle(a).color,
      };
    }),
  );

const SIDEBAR = "nav ul li svg";

async function phoneRects(browsers: { paired: (o: typeof PHONE) => Promise<Page> }) {
  const phone = await browsers.paired(PHONE);
  await phone.goto("/");
  await expect(phone.locator(SIDEBAR)).toHaveCount(3);
  return rects(phone, SIDEBAR);
}

for (const name of THEMES) {
  test(`${name}: the sidebar and the rail draw the dock's crisp pixel icons`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas") });
    const dock = await phoneRects(browsers);
    expect(dock.every((r) => r.length > 0)).toBe(true);

    const page = await browsers.paired(DESKTOP);
    await page.goto("/");
    await theme(page, name);
    for (const folded of [false, true]) {
      if (folded) {
        await page.getByRole("button", { name: "Fold the sidebar" }).click();
        await expect(page.getByRole("button", { name: "Show the sidebar" })).toBeVisible();
      }
      await expect(page.locator(SIDEBAR)).toHaveCount(3);
      expect(await page.locator("nav li path").count()).toBe(0);
      expect(await rects(page, SIDEBAR)).toEqual(dock);
      const all = await tabs(page);
      for (const [i, tab] of all.entries()) {
        const where = `${folded ? "rail" : "open"} #${i}`;
        expect([tab.svg.w, tab.svg.h], where).toEqual([16, 16]);
        expect(Number.isInteger(tab.svg.x) && Number.isInteger(tab.svg.y), `${where} at ${tab.svg.x},${tab.svg.y}`).toBe(true);
        expect(tab.shape, where).toBe("crispedges");
        expect(tab.paths, where).toBe(0);
        if (folded) {
          expect(Math.abs(tab.svg.cx - tab.link.cx), where).toBeLessThanOrEqual(0.5);
          expect(Math.abs(tab.svg.cy - tab.link.cy), where).toBeLessThanOrEqual(0.5);
          expect(tab.label.visible, where).toBe(false);
        } else {
          expect(tab.label.visible, where).toBe(true);
          expect(Math.abs(tab.svg.cy - tab.label.cy), where).toBeLessThanOrEqual(1);
        }
      }
      // fill = currentColor: idle (Bots), hovered (Bots), current (Chats).
      const bots = page.locator("nav ul li a").nth(1);
      const state = async (i: number) => (await tabs(page))[i];
      let tab = await state(1);
      expect(tab.iconColor).toBe(tab.linkColor);
      expect(tab.fills.every((f) => f === tab.linkColor)).toBe(true);
      const idle = tab.linkColor;
      await bots.hover();
      await expect.poll(async () => (await state(1)).linkColor).not.toBe(idle);
      tab = await state(1);
      expect(tab.iconColor).toBe(tab.linkColor);
      expect(tab.fills.every((f) => f === tab.linkColor)).toBe(true);
      await page.mouse.move(700, 400);
      await expect.poll(async () => (await state(1)).linkColor).toBe(idle);
      await expect(page.locator("nav ul li a").first()).toHaveAttribute("aria-current", "true");
      tab = await state(0);
      expect(tab.iconColor).toBe(tab.linkColor);
      expect(tab.fills.every((f) => f === tab.linkColor)).toBe(true);
    }
  });

  test(`${name}: the prompt's expand key is ⤢ then ⤡, unlike Send`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas") });
    for (const device of [DESKTOP, PHONE]) {
      const page = await browsers.paired(device);
      await newConversation(page, "atlas");
      await theme(page, name);
      const key = page.getByRole("button", { name: "Enlarge the message field" });
      const svg = key.locator("svg");
      const read = () => rects(page, `button[aria-pressed] svg`).then((r) => r[0]);
      await expect(svg.locator("rect")).toHaveCount(8);
      const out = await read();
      const send = (await rects(page, `button[aria-label="Send"] svg`))[0];
      expect(out).not.toEqual(send);
      await key.click();
      const back = page.getByRole("button", { name: "Shrink the message field" });
      await expect(back).toHaveAttribute("aria-pressed", "true");
      await expect(back.locator("svg rect")).toHaveCount(8);
      const inward = await read();
      expect(inward).not.toEqual(out);
      expect(inward).not.toEqual(send);
      expect(new Set(inward).size).toBe(8);
      await back.click();
      await expect(page.getByRole("button", { name: "Enlarge the message field" })).toBeVisible();
      expect(await read()).toEqual(out);
    }
  });
}
