// Pixel companions and the "Appearance" section of the bot editor. The corners
// are those of the tokens (src/lib/theme/tokens.css).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { box } from "./mockup";
import { newConversation } from "./helpers";
import { bot, DESKTOP, expect, MOCK, PHONE, test } from "./veloce";

const cell = (page: Page, x: number, y: number) => page.locator(`.cell[data-x="${x}"][data-y="${y}"]`);

async function center(page: Page, x: number, y: number) {
  const b = (await cell(page, x, y).boundingBox())!;
  return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
}

async function drag(page: Page, from: [number, number], to: [number, number]) {
  const a = await center(page, ...from);
  const b = await center(page, ...to);
  await page.mouse.move(a.x, a.y);
  await page.mouse.down();
  await page.mouse.move(b.x, b.y, { steps: 8 });
  await page.mouse.up();
}

/** A length of the tokens, as written there. */
const token = (page: Page, name: string) =>
  page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(), name);

const rows = (page: Page) =>
  page.evaluate(() => {
    const out: string[] = [];
    for (let y = 0; y < 12; y++) {
      let r = "";
      for (let x = 0; x < 12; x++) r += document.querySelector<HTMLElement>(`.cell[data-x="${x}"][data-y="${y}"]`)!.dataset.cell;
      out.push(r);
    }
    return out;
  });

/** The paths of the companion in the frame of the editor header. */
const drawing = (page: Page) =>
  page.locator('[data-testid="appearance"] .mood[data-state="idle"] .companion svg path').evaluateAll((ps) =>
    ps.map((p) => p.getAttribute("d")),
  );

test("the default companion comes from the name; the editor measures as the tokens", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas"), coder: bot("coder") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/bots/atlas");
  await expect(page.getByTestId("appearance")).toBeVisible();
  // Pixel companions: 12×12, crisp, in a tinted frame.
  const svg = await box(page, '[data-testid="appearance"] .mood .companion svg');
  expect(svg!.css.shapeRendering).toBe("crispedges");
  expect(await page.locator('[data-testid="appearance"] .mood .companion svg').first().getAttribute("viewBox")).toBe("0 0 12 12");
  // Asked 28, drawn 24: two whole pixels per cell at this screen ratio of 1.
  expect(svg!.w).toBe(24);
  const frame = await box(page, '[data-testid="appearance"] .mood .bot-frame');
  expect([frame!.w, frame!.h, frame!.css.borderTopLeftRadius, frame!.css.borderTopWidth]).toEqual([44, 44, await token(page, "--frame-radius-lg"), "1px"]);
  // The frame is tinted with the bot's color: not the plain surface.
  expect(frame!.css.backgroundColor).not.toBe((await box(page, '[data-testid="appearance"]'))!.css.backgroundColor);
  // The grid: 12×12, padding 6, gap 2, cells with a 1.5px radius.
  const grid = await box(page, ".grid");
  expect(grid!.css.paddingTop).toBe("6px");
  expect(grid!.css.borderTopLeftRadius).toBe(await token(page, "--frame-radius-grid"));
  expect(await page.locator(".cell").count()).toBe(144);
  expect((await box(page, ".cell"))!.css.borderTopLeftRadius).toBe("1.5px");
  const c0 = (await box(page, ".cell", 0))!;
  const c1 = (await box(page, ".cell", 1))!;
  expect(+(c1.x - c0.x - c0.w).toFixed(1)).toBe(2);
  const sw = (await box(page, ".swatch"))!;
  expect([sw.w, sw.h, sw.css.borderTopLeftRadius]).toEqual([24, 24, await token(page, "--radius-sm")]);
  // Four states, in this order.
  await expect(page.locator(".mood > span:last-child")).toHaveText(["At rest", "Working", "Waiting for approval", "Error"]);
  // The same name gives the same companion, another name another one.
  const a = await drawing(page);
  await page.reload();
  await expect(page.locator(".cell").first()).toBeVisible();
  expect(await drawing(page)).toEqual(a);
  await page.goto("/bots/coder");
  await expect(page.getByTestId("appearance")).toBeVisible();
  expect(await drawing(page)).not.toEqual(a);
});

test("a drawing is saved in the bot file, seen on another device, and can be reset", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const file = join(veloce.data, "bots/atlas.toml");
  const page = await browsers.paired(DESKTOP);
  await page.goto("/bots/atlas");
  await page.getByRole("button", { name: "Shape 1" }).click();
  await page.getByRole("button", { name: "Body: #38BDF8" }).click();
  await page.getByRole("button", { name: "Eyes: #FDE68A" }).click();
  // Drag paints a line; touching a painted cell with the same brush erases it.
  await drag(page, [0, 0], [3, 0]);
  expect((await rows(page))[0]).toBe("1111........");
  await page.mouse.click(...(Object.values(await center(page, 1, 0)) as [number, number]));
  expect((await rows(page))[0]).toBe("1.11........");
  await page.getByRole("radio", { name: "Eyes" }).click();
  await page.mouse.click(...(Object.values(await center(page, 11, 11)) as [number, number]));
  expect((await rows(page))[11]).toBe("...........3");
  await page.getByRole("radio", { name: "Erase" }).click();
  await page.mouse.click(...(Object.values(await center(page, 11, 11)) as [number, number]));
  expect((await rows(page))[11]).toBe("............");
  // The preview follows at once.
  const live = await drawing(page);
  expect(live.join()).toContain("M0 0h1v1h-1z");

  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/\/bots$/);
  const text = readFileSync(file, "utf8");
  expect(text).toContain("[appearance]");
  expect(text).toContain('body = "#38BDF8"');
  expect(text).toContain('eyes = "#FDE68A"');
  expect(text).toContain('"1.11........"');

  // Another device sees the same drawing, since it comes from the server.
  const other = await browsers.paired(PHONE);
  await other.goto("/bots/atlas");
  await expect(other.getByTestId("appearance")).toBeVisible();
  expect((await rows(other))[0]).toBe("1.11........");

  // Reset: back to the default, and the file no longer has it.
  await page.goto("/bots/atlas");
  await expect(page.getByRole("button", { name: "Reset" })).toBeEnabled();
  await page.getByRole("button", { name: "Reset" }).click();
  await expect(page.getByRole("button", { name: "Reset" })).toBeDisabled();
  await page.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/\/bots$/);
  expect(readFileSync(file, "utf8")).not.toContain("appearance");
});

test("the grid is usable with a finger on a phone", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(PHONE);
  await page.goto("/bots/atlas");
  await page.getByRole("button", { name: "Shape 1" }).click();
  // The touches below are aimed at the screen: the grid must be on it, clear of the top bar.
  await page.locator(".grid").evaluate((g) => g.scrollIntoView({ block: "center" }));
  const grid = await box(page, ".grid");
  const c0 = (await box(page, ".cell", 0))!;
  // 390px wide: cells of at least 22px, no sideways overflow.
  expect(c0.w).toBeGreaterThanOrEqual(22);
  expect(grid!.x + grid!.w).toBeLessThanOrEqual(390);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  // A finger: touch pointer events, down on one cell, move across, up.
  await page.evaluate(
    ([a, b]) => {
      const g = document.querySelector(".grid")!;
      const fire = (type: string, p: { x: number; y: number }, target: Element) =>
        target.dispatchEvent(
          new PointerEvent(type, { pointerType: "touch", pointerId: 7, isPrimary: true, bubbles: true, button: 0, clientX: p.x, clientY: p.y }),
        );
      fire("pointerdown", a, g);
      for (let i = 1; i <= 6; i++) fire("pointermove", { x: a.x + ((b.x - a.x) * i) / 6, y: a.y }, g);
      fire("pointerup", b, g);
    },
    [await center(page, 0, 0), await center(page, 4, 0)],
  );
  expect((await rows(page))[0]).toBe("11111.......");
  // The four states fit in a row and the swatches have a 40px tap area.
  const moods = await page.locator(".mood").evaluateAll((els) => els.map((e) => e.getBoundingClientRect().right));
  expect(Math.max(...moods)).toBeLessThanOrEqual(390);
  const tap = await page.locator(".swatch").first().evaluate((el) => parseFloat(getComputedStyle(el, "::after").width));
  expect(tap).toBe(40);
});

test("companions are calm: one animation per state, none when motion is reduced", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await page.goto("/bots/atlas");
  await expect(page.getByTestId("appearance")).toBeVisible();
  const anim = (state: string) =>
    page.evaluate((state) => {
      const m = document.querySelector(`.mood[data-state="${state}"] .companion`)!;
      const names = [...m.querySelectorAll("svg, path")].map((e) => getComputedStyle(e).animationName).filter((n) => n !== "none");
      return names.map((n) => n.replace(/^svelte-\w+-/, ""));
    }, state);
  expect(await anim("idle")).toEqual([expect.stringMatching(/rest$/)]);
  expect((await anim("stream")).join()).toMatch(/work/);
  expect((await anim("permission")).join()).toMatch(/wait/);
  expect((await anim("error")).join()).toMatch(/error/);
  // The error state turns the eyes to the danger color.
  const eyes = await page.locator('.mood[data-state="error"] .eyes').evaluate((e) => getComputedStyle(e).fill);
  const danger = await page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--danger").trim());
  expect(danger).not.toBe("");
  expect(eyes).not.toBe(await page.locator('.mood[data-state="idle"] .eyes').evaluate((e) => getComputedStyle(e).fill));
  // System preference.
  await page.emulateMedia({ reducedMotion: "reduce" });
  for (const s of ["idle", "stream", "permission", "error"]) expect(await anim(s)).toEqual([]);
  // Still, the state reads: eyes aside at work, up when waiting, in the danger color on error.
  const pose = (state: string) => page.locator(`.mood[data-state="${state}"] .eyes`).evaluate((e) => getComputedStyle(e).transform);
  expect(await pose("idle")).toBe("none");
  expect(await pose("stream")).toBe("matrix(1, 0, 0, 1, 1, 0)");
  expect(await pose("permission")).toBe("matrix(1, 0, 0, 1, 0, -1)");
  await page.emulateMedia({ reducedMotion: "no-preference" });
  expect((await anim("stream")).length).toBeGreaterThan(0);
  // The "No animation" option of the settings.
  await page.goto("/settings/appearance");
  await page.getByRole("checkbox", { name: /animation/i }).check();
  await page.goto("/bots/atlas");
  await expect(page.getByTestId("appearance")).toBeVisible();
  for (const s of ["idle", "stream", "permission", "error"]) expect(await anim(s)).toEqual([]);
});

test("Mochi is gone: no choice of faces, pixel companions where it was", async ({ veloce, browsers }) => {
  await veloce.install({ atlas: bot("atlas") });
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await page.goto("/settings/appearance");
  await expect(page.getByText("Bot faces")).toHaveCount(0);
  await expect(page.locator("svg.mochi")).toHaveCount(0);
  for (const path of ["/", "/new", "/bots", "/settings/appearance", "/rights"]) {
    await page.goto(path);
    await expect(page.locator("main")).toBeVisible();
    await expect(page.locator(".companion svg")).not.toHaveCount(0);
    expect(await page.locator("svg.mochi").count()).toBe(0);
  }
  void MOCK;
});
