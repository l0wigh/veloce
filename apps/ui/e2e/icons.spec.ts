// The sidebar (open and folded) draws the same 16×16 line icons as the mobile dock;
// the prompt's expand key is ⤢ then ⤡. One path each, the colour of the text.
import type { Page } from "@playwright/test";
import { newConversation } from "./helpers";
import { openSteps, tappable, token } from "./mockup";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const THEMES = ["nocturne", "daylight"] as const;
const theme = (page: Page, name: (typeof THEMES)[number]) =>
  page.evaluate((t) => (document.documentElement.dataset.theme = t), name);

/** The drawing of every icon under `selector`: its paths. */
const drawings = (page: Page, selector: string): Promise<string[]> =>
  page.evaluate(
    (s) => [...document.querySelectorAll(s)].map((svg) => [...svg.querySelectorAll("path")].map((p) => p.getAttribute("d")).join(" ")),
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
        box: svg.getAttribute("viewBox"),
        paths: svg.querySelectorAll("path").length,
        stroke: getComputedStyle(svg).stroke,
        fill: getComputedStyle(svg).fill,
        iconColor: getComputedStyle(svg).color,
        linkColor: getComputedStyle(a).color,
      };
    }),
  );

const SIDEBAR = "nav ul li svg";

async function phoneIcons(browsers: { paired: (o: typeof PHONE) => Promise<Page> }) {
  const phone = await browsers.paired(PHONE);
  await phone.goto("/");
  await expect(phone.locator(".mnav-capsule a svg")).toHaveCount(5);
  return drawings(phone, ".mnav-capsule a svg");
}

for (const name of THEMES) {
  test(`${name}: the sidebar and the rail draw the dock's line icons`, async ({ veloce, browsers }) => {
    await veloce.install({ atlas: bot("atlas") });
    const dock = await phoneIcons(browsers);
    expect(dock.every((r) => r.length > 0)).toBe(true);

    const page = await browsers.paired(DESKTOP);
    await page.goto("/");
    await theme(page, name);
    for (const folded of [false, true]) {
      if (folded) {
        await page.getByRole("button", { name: "Fold the sidebar" }).click();
        await expect(page.getByRole("button", { name: "Show the sidebar" })).toBeVisible();
      }
      await expect(page.locator(SIDEBAR)).toHaveCount(5);
      expect(await drawings(page, SIDEBAR)).toEqual(dock);
      const all = await tabs(page);
      for (const [i, tab] of all.entries()) {
        const where = `${folded ? "rail" : "open"} #${i}`;
        expect([tab.svg.w, tab.svg.h], where).toEqual([16, 16]);
        expect(tab.box, where).toBe("0 0 24 24");
        expect(tab.paths, where).toBe(1);
        expect(tab.fill, where).toBe("none");
        if (folded) {
          expect(Math.abs(tab.svg.cx - tab.link.cx), where).toBeLessThanOrEqual(0.5);
          expect(Math.abs(tab.svg.cy - tab.link.cy), where).toBeLessThanOrEqual(0.5);
          expect(tab.label.visible, where).toBe(false);
        } else {
          expect(tab.label.visible, where).toBe(true);
          expect(Math.abs(tab.svg.cy - tab.label.cy), where).toBeLessThanOrEqual(1);
        }
      }
      // stroke = currentColor: idle (Bots), hovered (Bots), current (Chats). Overview comes first.
      const bots = page.locator("nav ul li a").nth(2);
      const state = async (i: number) => (await tabs(page))[i];
      let tab = await state(2);
      expect(tab.iconColor).toBe(tab.linkColor);
      expect(tab.stroke).toBe(tab.linkColor);
      const idle = tab.linkColor;
      await bots.hover();
      await expect.poll(async () => (await state(2)).linkColor).not.toBe(idle);
      tab = await state(2);
      expect(tab.iconColor).toBe(tab.linkColor);
      expect(tab.stroke).toBe(tab.linkColor);
      await page.mouse.move(700, 400);
      await expect.poll(async () => (await state(2)).linkColor).toBe(idle);
      await expect(page.locator("nav ul li a").nth(1)).toHaveAttribute("aria-current", "true");
      tab = await state(1);
      expect(tab.iconColor).toBe(tab.linkColor);
      expect(tab.stroke).toBe(tab.linkColor);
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
      const read = () => drawings(page, "button[aria-pressed] svg").then((d) => d[0]);
      await expect(svg.locator("path")).toHaveCount(1);
      await expect(svg).toHaveAttribute("width", "14");
      await expect(svg).toHaveAttribute("height", "14");
      expect(await tappable(key)).toBe(true);
      const out = await read();
      const send = (await drawings(page, `button[aria-label="Send"] svg`))[0];
      expect(out).not.toEqual(send);
      await key.click();
      const back = page.getByRole("button", { name: "Shrink the message field" });
      await expect(back).toHaveAttribute("aria-pressed", "true");
      await expect(back.locator("svg path")).toHaveCount(1);
      const inward = await read();
      expect(inward).not.toEqual(out);
      expect(inward).not.toEqual(send);
      await back.click();
      await expect(page.getByRole("button", { name: "Enlarge the message field" })).toBeVisible();
      expect(await read()).toEqual(out);
    }
  });
}

// ---------------------------------------------------------------- the judge's mark
type Verdict = "sure" | "unsure" | "refused";
const MARKS = {
  sure: { label: "Checked automatically", color: "--accent-text" },
  unsure: { label: "Automatic check: not sure", color: "--accent-warn" },
  refused: { label: "Automatic check: not sure, then refused", color: "--danger" },
} as const;

/** A page whose first tool call is told judged as `verdict` (the judge is not run here). */
async function judged(page: Page, verdict: Verdict) {
  await page.context().routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((raw) => server.send(raw));
    server.onMessage((raw) => {
      const m = JSON.parse(String(raw));
      const e = m.params;
      if (m.method === "event" && e?.type === "tool_result" && verdict === "refused") {
        e.content = "refused by policy: not sure";
        e.is_error = true;
        return ws.send(JSON.stringify(m));
      }
      if (m.method === "event" && e?.type === "tool_call_requested") {
        ws.send(raw as string);
        const { conversation, id } = e;
        const call_id = e.call.id;
        const reason = "the command only reads";
        const event = { type: "judged", id, call_id, allowed: verdict === "sure", reason };
        return ws.send(JSON.stringify({ jsonrpc: "2.0", method: "event", params: { conversation, ...event } }));
      }
      ws.send(raw as string);
    });
  });
}

for (const name of THEMES) {
  for (const [verdict, mark] of Object.entries(MARKS) as [Verdict, (typeof MARKS)[Verdict]][]) {
    test(`${name}: the judge's ${verdict} mark is a line icon that never covers the title`, async ({ veloce, browsers }) => {
      await veloce.install({ atlas: bot("atlas", "yolo") });
      for (const device of [DESKTOP, PHONE]) {
        const page = await browsers.paired(device);
        await judged(page, verdict);
        await newConversation(page, "atlas");
        await theme(page, name);
        await page.getByRole("textbox", { name: "Message atlas" }).fill(`!call write ${JSON.stringify({ path: "a-rather-long-name-of-a-file-in-some/deep/folder/for-the-title.txt", content: "a" })}`);
        await page.getByRole("button", { name: "Send" }).click();
        const icon = page.getByRole("img", { name: mark.label });
        // A call let through or waiting is folded with the steps; a refused one stays in sight.
        if (verdict !== "refused") {
          await expect(page.locator(".steps > button.summary")).toHaveCount(1);
          await openSteps(page);
        }
        await expect(icon).toHaveCount(1);
        await expect(page.getByText("Checked automatically")).toHaveCount(0);
        await expect(icon).toHaveAttribute("title", mark.label);
        const got = await icon.evaluate((el) => {
          const svg = el.querySelector("svg")!;
          const r = svg.getBoundingClientRect();
          return { paths: svg.querySelectorAll("path").length, w: r.width, h: r.height, color: getComputedStyle(svg).color, stroke: getComputedStyle(svg).stroke };
        });
        const want = await token(page, `var(${mark.color})`);
        expect(got.paths).toBe(1);
        expect([got.w, got.h]).toEqual([16, 16]);
        expect(got.color).toBe(want);
        expect(got.stroke).toBe(want);
        // Title, mark and state never overlap, and nothing overflows the line.
        const line = icon.locator("xpath=ancestor::div[contains(@class,'cartouche')]");
        await expect(line).toHaveCount(1);
        const b = await line.locator(":scope > .row").evaluate((s) => {
          const r = (e: Element | null) => e?.getBoundingClientRect();
          const box = (e: Element | null) => { const x = r(e)!; return [x.left, x.right]; };
          const text = s.querySelector(".text") as HTMLElement;
          return {
            text: box(text),
            note: box(s.querySelector(".note")),
            line: box(s),
          };
        });
        expect(b.text[1], `text before note (${device.viewport!.width})`).toBeLessThanOrEqual(b.note[0] + 0.5);
        expect(b.note[1]).toBeLessThanOrEqual(b.line[1] + 0.5);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
      }
    });
  }
}
