// The whole app against the mock-up (specs/0.6.0-design/veloce_maquette_compl_te.html): keys,
// dark lines, the floating dock, the logo, every page. Numbers measured in the mock-up
// (desktop 1280×800, phone 390×780, dark and light) and asserted on our own pages.
import type { Page } from "@playwright/test";
import { look, newConversation, say, write } from "./helpers";
import { box, px } from "./mockup";
import { bot, DESKTOP, expect, PHONE, test } from "./veloce";

const THEMES = ["nocturne", "daylight"] as const;
const SIZES = {
  desktop: { width: 1280, height: 800 },
  phone: { width: 390, height: 780 },
  phone600: { width: 390, height: 600 },
} as const;
const theme = (page: Page, name: (typeof THEMES)[number]) =>
  page.evaluate((t) => (document.documentElement.dataset.theme = t), name);
async function settle(page: Page) {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  await expect
    .poll(() =>
      page.evaluate(
        () =>
          document
            .getAnimations()
            .filter((a) => a.playState === "running" && a.effect?.getComputedTiming().iterations !== Infinity)
            .length,
      ),
    )
    .toBe(0);
}
const near = (value: number, expected: number, tolerance = 0.6) =>
  expect(Math.abs(value - expected), `${value} vs ${expected}`).toBeLessThanOrEqual(tolerance);

// The logo of the mock-up, path by path.
const LOGO = [
  "M 8 15 L 35 15 L 38.6 17.5 L 50 36.5 L 44.6 45.5 L 31.7 24.17 L 27.5 24.17 L 50 61.67 L 43 73.33 Z",
  "M 92 15 L 65 15 L 61.4 17.5 L 44.6 45.5 L 55.5 45.5 L 68.3 24.17 L 72.5 24.17 L 50 61.67 L 57 73.33 Z",
  "M 50 36.5 L 55.5 45.5 L 44.6 45.5 Z",
  "M 50 61.67 L 57 73.33 L 50 85 L 43 73.33 Z",
];
const logos = (page: Page) =>
  page.evaluate(
    (paths) =>
      [...document.querySelectorAll("svg[viewBox='0 0 100 100']")].map((svg) => ({
        w: svg.getBoundingClientRect().width,
        same: [...svg.querySelectorAll("path")].map((p) => p.getAttribute("d")).join("|") === paths.join("|"),
        fills: [...svg.querySelectorAll("path")].map((p) => getComputedStyle(p).fill),
      })),
    LOGO,
  );

const KEY = {
  dark: {
    primary: { bg: "rgb(5, 150, 105)", border: "rgba(255, 255, 255, 0.1)", shadow: "rgba(255, 255, 255, 0.16) 0px 1px 0px 0px inset, rgb(6, 78, 59) 0px 2px 0px 0px" },
    standard: { bg: "rgb(32, 36, 47)", border: "rgba(255, 255, 255, 0.08)", shadow: "rgba(255, 255, 255, 0.06) 0px 1px 0px 0px inset, rgba(0, 0, 0, 0.55) 0px 2px 0px 0px" },
    danger: { bg: "rgb(190, 18, 60)", border: "rgba(255, 255, 255, 0.1)", shadow: "rgba(255, 255, 255, 0.14) 0px 1px 0px 0px inset, rgb(136, 19, 55) 0px 2px 0px 0px" },
  },
  light: {
    primary: { bg: "rgb(5, 150, 105)", border: "rgb(4, 120, 87)", shadow: "rgba(255, 255, 255, 0.22) 0px 1px 0px 0px inset, rgb(6, 95, 70) 0px 2px 0px 0px" },
    standard: { bg: "rgb(255, 255, 255)", border: "rgb(213, 217, 226)", shadow: "rgb(255, 255, 255) 0px 1px 0px 0px inset, rgb(213, 217, 226) 0px 2px 0px 0px" },
    danger: { bg: "rgb(225, 29, 72)", border: "rgb(190, 18, 60)", shadow: "rgba(255, 255, 255, 0.2) 0px 1px 0px 0px inset, rgb(159, 18, 57) 0px 2px 0px 0px" },
  },
} as const;

async function install(veloce: { install: (b: Record<string, string>) => Promise<void> }) {
  await veloce.install({ atlas: bot("atlas"), careful: bot("careful", "strict") });
}

// ---------------------------------------------------------------- keys & dark lines
test("keys: primary, standard, danger — the bevel of the mock-up, nothing jumps on hover, pressing sinks", async ({
  veloce,
  browsers,
}) => {
  test.setTimeout(90_000);
  await install(veloce);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await page.goto("/");
  await expect(page.getByRole("link", { name: /New conversation/ }).or(page.getByRole("button", { name: /New/ })).first()).toBeVisible();
  const primary = page.getByRole("button", { name: /^\+ New/ });
  await expect(primary).toBeVisible();
  await page.getByRole("button", { name: /Rename/ }).first().click();
  const cancel = page.getByRole("dialog").getByRole("button", { name: "Cancel" });
  await expect(cancel).toBeVisible();
  await cancel.focus();
  const rename = page.getByRole("dialog").getByRole("button", { name: /Rename|Save/ }).last();
  await page.keyboard.press("Escape");
  void rename;
  await page.getByRole("button", { name: /Delete/ }).first().click();
  const danger = page.getByRole("dialog").getByRole("button", { name: "Delete" });
  await expect(danger).toBeVisible();

  const probes: [keyof (typeof KEY)["dark"], () => ReturnType<Page["locator"]>][] = [
    ["danger", () => danger],
    ["standard", () => page.getByRole("dialog").getByRole("button", { name: "Cancel" })],
  ];
  for (const [name, th] of [["nocturne", "dark"], ["daylight", "light"]] as const) {
    await theme(page, name);
    await settle(page);
    for (const [kind, find] of probes) {
      const css = await find().evaluate((el) => {
        const s = getComputedStyle(el);
        return { bg: s.backgroundColor, border: s.borderTopColor, shadow: s.boxShadow, radius: s.borderTopLeftRadius, h: el.getBoundingClientRect().height };
      });
      const want = KEY[th][kind];
      expect(css.bg, `${kind} ${th}`).toBe(want.bg);
      expect(css.border, `${kind} border ${th}`).toBe(want.border);
      expect(css.shadow, `${kind} shadow ${th}`).toBe(want.shadow);
      expect(css.radius).toBe("8px");
      near(css.h, 36, 0.6);
      // Never a white border on dark.
      if (th === "dark") expect(css.border).not.toMatch(/^rgb\(255, 255, 255\)$|^rgba\(255, 255, 255, (0\.[2-9]|1)\)$/);
    }
  }
  // Pressing: sinks 1.5px, the lip squashed; hover moves nothing.
  const k = page.getByRole("dialog").getByRole("button", { name: "Cancel" });
  await k.hover();
  await settle(page);
  expect(["none", "matrix(1, 0, 0, 1, 0, 0)"]).toContain(await k.evaluate((el) => getComputedStyle(el).transform));
  await page.mouse.down();
  await expect.poll(() => k.evaluate((el) => getComputedStyle(el).transform)).toBe("matrix(1, 0, 0, 1, 0, 1.5)");
  expect(await k.evaluate((el) => getComputedStyle(el).boxShadow)).toMatch(/0px 0\.5px 0px 0px/);
  await page.mouse.move(0, 0);
  await page.mouse.up();
  await page.keyboard.press("Escape");

  // Primary, on the list.
  await theme(page, "nocturne");
  await settle(page);
  const p = await primary.evaluate((el) => {
    const s = getComputedStyle(el);
    return { bg: s.backgroundColor, border: s.borderTopColor, shadow: s.boxShadow };
  });
  expect(p).toEqual({ bg: KEY.dark.primary.bg, border: KEY.dark.primary.border, shadow: KEY.dark.primary.shadow });
  await theme(page, "daylight");
  await settle(page);
  expect(await primary.evaluate((el) => getComputedStyle(el).boxShadow)).toBe(KEY.light.primary.shadow);
});

test("dark: stepped surfaces and faint filets, no aggressive outline", async ({ veloce, browsers }) => {
  await install(veloce);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await page.goto("/");
  await theme(page, "nocturne");
  await settle(page);
  const col = (sel: string, prop: "backgroundColor" | "borderTopColor") =>
    page.locator(sel).first().evaluate((el, p) => getComputedStyle(el)[p as "backgroundColor"], prop);
  expect(await col(".shell", "backgroundColor")).toBe("rgb(9, 10, 13)");
  expect(await col("main", "backgroundColor")).toBe("rgb(19, 21, 27)");
  expect(await col("main", "borderTopColor")).toMatch(/^rgba\(255, 255, 255, 0\.0[6-8]\)$/);
  expect(await col("main li", "backgroundColor")).toBe("rgb(23, 26, 34)");
  expect(await col("main li", "borderTopColor")).toMatch(/^rgba\(255, 255, 255, 0\.0[6-8]\)$/);
  // No visible element draws a light border at more than 16% white on the list page.
  const loud = await page.evaluate(() =>
    [...document.querySelectorAll("*")].flatMap((el) => {
      const s = getComputedStyle(el);
      if (s.borderTopWidth === "0px" || s.borderTopStyle === "none") return [];
      const m = s.borderTopColor.match(/rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)/);
      if (!m) return [];
      const [r, g, b] = [+m[1], +m[2], +m[3]];
      const a = m[4] === undefined ? 1 : +m[4];
      return r > 200 && g > 200 && b > 200 && a > 0.16 ? [el.tagName + "." + el.className] : [];
    }),
  );
  expect(loud).toEqual([]);
});

// ---------------------------------------------------------------- the dock
test("phone: the floating dock, its tabs, the amber dot, room under the content, the compact New key", async ({
  veloce,
  browsers,
}) => {
  test.setTimeout(120_000);
  await install(veloce);
  const page = await browsers.paired(PHONE);
  for (let i = 0; i < 7; i++) await newConversation(page, "atlas");
  await page.goto("/");
  await expect(page.locator("nav ul")).toBeVisible();

  for (const name of THEMES) {
    await theme(page, name);
    await settle(page);
    const dock = (await box(page, "nav ul"))!;
    near(dock.x, 16);
    near(dock.w, 358);
    near(dock.h, 59, 1.1);
    near(780 - (dock.y + dock.h), 12);
    expect(dock.css.borderTopLeftRadius).toBe("16px");
    expect(dock.css.display).toBe("flex");
    near(px(dock.css.paddingTop), 5);
    near(px(dock.css.gap), 5);
    expect(dock.css.borderTopWidth).toBe("1px");
    expect(dock.css.boxShadow).toMatch(name === "nocturne" ? /rgba\(0, 0, 0, 0\.44\) 0px 10px 28px/ : /0px 8px 24px/);
    expect(dock.css.backgroundColor).toBe(name === "nocturne" ? "rgb(22, 25, 34)" : "rgb(255, 255, 255)");

    const wrap = (await box(page, "nav"))!;
    near(px(wrap.css.paddingTop), 20);
    near(wrap.y + wrap.h, 780);
    expect(wrap.css.backgroundImage).toMatch(/linear-gradient/);

    const tabs = page.locator("nav li a");
    await expect(tabs).toHaveCount(5);
    // Only the current tab shows its name; the four others share the rest.
    await expect(page.locator("nav li .label:visible")).toHaveText(["Chats"]);
    const active = (await box(page, 'nav li a[aria-current="true"]'))!;
    const widths = await tabs.evaluateAll((all) => all.map((a) => a.getBoundingClientRect().width));
    const others = widths.filter((_, i) => i !== 1);
    // (358 − 2 border − 2×5 padding − 4×5 gaps − the current tab) / 4.
    for (const w of others) near(w, (326 - active.w) / 4, 1.1);
    expect(Math.min(...others)).toBeGreaterThanOrEqual(40);
    expect(active.w).toBeGreaterThan(others[0]);
    near(active.h, 46, 1.1);
    expect(active.css.fontSize).toBe("13px");
    expect(active.css.fontWeight).toBe("600");
    // The tint is drawn by the bar, under the current tab.
    const tint = await page.locator("nav ul").evaluate((el) => {
      const s = getComputedStyle(el, "::before");
      return {
        x: el.getBoundingClientRect().x + 1 + new DOMMatrix(s.transform).m41,
        w: parseFloat(s.width),
        bg: s.backgroundColor,
        border: s.borderTopColor,
        r: s.borderTopLeftRadius,
        shadow: s.boxShadow,
      };
    });
    near(tint.x, active.x, 1.1);
    near(tint.w, active.w, 1.1);
    expect(tint.r).toBe("11px");
    expect(tint.bg).toBe(name === "nocturne" ? "rgba(16, 185, 129, 0.14)" : "rgba(5, 150, 105, 0.1)");
    expect(tint.border).toBe(name === "nocturne" ? "rgba(16, 185, 129, 0.28)" : "rgba(5, 150, 105, 0.28)");
    expect(tint.shadow).toBe(name === "nocturne" ? "rgba(0, 0, 0, 0.28) 0px -2px 0px 0px inset" : "rgba(5, 150, 105, 0.18) 0px -2px 0px 0px inset");
    // Pixel icons, 16×16, crisp.
    const icons = await page.locator("nav li .pix svg").evaluateAll((all) =>
      all.map((s) => ({ w: s.getBoundingClientRect().width, h: s.getBoundingClientRect().height, r: getComputedStyle(s).shapeRendering })),
    );
    expect(icons).toEqual([1, 2, 3, 4, 5].map(() => ({ w: 16, h: 16, r: "crispedges" })));
    const inactive = (await box(page, 'nav li a:not([aria-current="true"])'))!;
    expect(inactive.css.borderTopColor).toBe("rgba(0, 0, 0, 0)");
    expect(inactive.css.fontWeight).toBe("500");
  }

  // The content: room for the dock at the end, and the last card shows whole.
  const scroll = (await box(page, ".scroll"))!;
  near(px(scroll.css.paddingBottom), 96, 0.6);
  // Room for the floating top island (--island-clear) before the first line.
  near(px(scroll.css.paddingTop), 74);
  near(px(scroll.css.paddingLeft), 16);
  await page.locator(".scroll").evaluate((el) => (el.scrollTop = el.scrollHeight));
  const lastDelete = page.getByRole("button", { name: /Delete/ }).last();
  const bottom = (await lastDelete.boundingBox())!;
  const dockTop = (await box(page, "nav ul"))!.y;
  expect(bottom.y + bottom.height).toBeLessThanOrEqual(dockTop);
  await expect(page.getByRole("button", { name: /Rename/ }).last()).toBeInViewport({ ratio: 1 });

  // "+ New": a compact key, 36 to 40px, in the header, centred with the title.
  const header = (await box(page, "header"))!;
  const add = (await box(page, "header .key.primary"))!;
  expect(add.h).toBeGreaterThanOrEqual(36);
  expect(add.h).toBeLessThanOrEqual(40);
  near(add.y + add.h / 2, header.y + header.h / 2, 1.5);
  expect(add.x + add.w).toBeLessThanOrEqual(390 - 15.5);
  const logo = (await box(page, "header svg"))!;
  near(logo.w, 20);
  // Inside the floating island: --island-side, its border and padding, and the brand's.
  near(logo.x, 16 + 1 + 8 + 4);

  // The amber dot: a request waits.
  await newConversation(page, "careful");
  await say(page, "careful", write("notes.txt", "hello"));
  await expect(page.getByRole("button", { name: "Look at the request" })).toBeVisible();
  await page.goto("/");
  const dot = await page.locator("nav li .dot").first().evaluate((el) => {
    const s = getComputedStyle(el);
    return { w: s.width, h: s.height, bg: s.backgroundColor, r: s.borderTopLeftRadius };
  });
  expect(dot).toEqual({ w: "6px", h: "6px", bg: "rgb(245, 158, 11)", r: "50%" });
});

// ---------------------------------------------------------------- the logo
test("the logo is the mock-up's own V, on every screen that shows it", async ({ veloce, browsers }) => {
  test.setTimeout(90_000);
  await install(veloce);
  const page = await browsers.paired(DESKTOP);
  await page.goto("/");
  let all = await logos(page);
  expect(all.length).toBeGreaterThanOrEqual(1);
  expect(all.every((l) => l.same)).toBe(true);
  near(all[0].w, 22);

  await page.goto("/settings/appearance");
  await expect(page.locator(".tile.dark")).toBeVisible();
  all = await logos(page);
  expect(all.length).toBeGreaterThanOrEqual(4); // sidebar, two tiles, the icon
  expect(all.every((l) => l.same)).toBe(true);
  const tiles = await page.evaluate(() =>
    Object.fromEntries(
      [".tile.dark", ".tile.light", ".app-icon"].map((s) => {
        const el = document.querySelector(s)!;
        const c = getComputedStyle(el);
        return [s, { bg: c.backgroundColor, border: c.borderTopColor, w: el.getBoundingClientRect().width, r: c.borderTopLeftRadius }];
      }),
    ),
  );
  expect(tiles[".tile.dark"]).toMatchObject({ bg: "rgb(9, 10, 13)", border: "rgb(37, 42, 55)", r: "10px" });
  expect(tiles[".tile.light"]).toMatchObject({ bg: "rgb(255, 255, 255)", border: "rgb(220, 225, 234)", r: "10px" });
  expect(tiles[".app-icon"]).toMatchObject({ bg: "rgb(9, 10, 13)", w: 44, r: "12px" });
  // The diamond: mint in the dark preview, lighter mint in the light one.
  const diamonds = await page.evaluate(() => [".tile.dark", ".tile.light"].map((s) => getComputedStyle(document.querySelectorAll(`${s} path`)[3]).fill));
  expect(diamonds).toEqual(["rgb(153, 246, 208)", "rgb(110, 231, 183)"]);

  await page.goto("/pair");
  await expect(page).toHaveURL("/"); // already paired
  const fresh = await browsers.open(DESKTOP);
  await fresh.goto("/pair");
  expect((await logos(fresh)).every((l) => l.same)).toBe(true);
  expect((await logos(fresh)).length).toBeGreaterThan(0);
});

test("the first run shows the logo", async ({ veloce, browsers }) => {
  await veloce.install({});
  const page = await browsers.paired(DESKTOP);
  await expect(page).toHaveURL(/\/setup$/);
  const all = await logos(page);
  expect(all.length).toBeGreaterThanOrEqual(2); // sidebar and page
  expect(all.every((l) => l.same)).toBe(true);
});

/** Nothing sticks out sideways, at the three sizes, in both themes. */
async function noOverflow(page: Page, what: string) {
  for (const size of Object.values(SIZES)) {
    await page.setViewportSize(size);
    for (const name of THEMES) {
      await theme(page, name);
      await settle(page);
      const bad = await page.evaluate(() =>
        [document.documentElement, document.body, ...document.querySelectorAll("main, .scroll, .column, dialog, form")]
          .filter((el) => el.scrollWidth > el.clientWidth)
          .map((el) => el.tagName + "." + (el as HTMLElement).className),
      );
      expect(bad, `${what} ${size.width}×${size.height} ${name}`).toEqual([]);
    }
  }
}

test("pairing, first run and the permission window do not overflow", async ({ veloce, browsers }) => {
  test.setTimeout(120_000);
  await veloce.install({});
  const fresh = await browsers.open(DESKTOP);
  await fresh.goto("/pair");
  await noOverflow(fresh, "pair");
  const page = await browsers.paired(DESKTOP);
  await expect(page).toHaveURL(/\/setup$/);
  await noOverflow(page, "first run");
  await veloce.stop();
  await veloce.install({ careful: bot("careful", "strict") });
  const other = await browsers.paired(DESKTOP);
  await newConversation(other, "careful");
  await say(other, "careful", write("notes.txt", "hello"));
  await noOverflow(other, "permission toast");
  await look(other);
  await noOverflow(other, "permission window");
});

// ---------------------------------------------------------------- every page, every size
const PAGES = [
  "/", "/new", "/bots", "/bots/new", "/bots/atlas", "/rights", "/cron", "/settings",
  "/settings/appearance", "/settings/providers", "/settings/mcp", "/settings/usage",
  "/settings/limits", "/settings/devices", "/settings/application", "/c/1",
];

for (const [device, options] of [["desktop", DESKTOP], ["phone", PHONE]] as const) {
  test(`${device}: every page — no sideways overflow, touch targets, 16px fields, dark and light`, async ({
    veloce,
    browsers,
  }) => {
    test.setTimeout(240_000);
    await install(veloce);
    const page = await browsers.paired(options);
    await newConversation(page, "atlas");
    const sizes = device === "desktop" ? (["desktop"] as const) : (["phone", "phone600"] as const);
    for (const size of sizes) {
      await page.setViewportSize(SIZES[size]);
      for (const path of PAGES) {
        await page.goto(path);
        await expect(page.locator("main")).toBeVisible();
        await page.waitForLoadState("networkidle");
        for (const name of THEMES) {
          await theme(page, name);
          await settle(page);
          const over = await page.evaluate(() => {
            const w = (el: Element) => ({ s: el.scrollWidth, c: el.clientWidth });
            const bad = [document.documentElement, document.body, ...document.querySelectorAll("main, .scroll, .column, form")]
              .map((el) => ({ el: el.tagName + "." + (el as HTMLElement).className, ...w(el) }))
              .filter((x) => x.s > x.c);
            return bad;
          });
          expect(over, `${path} ${size} ${name}`).toEqual([]);
        }
        if (device === "phone" && size === "phone") {
          // Fields are 16px (iOS does not zoom); every key can be hit on 40px.
          const small = await page.evaluate(() =>
            [...document.querySelectorAll("input:not([type=checkbox]):not([type=radio]):not([type=file]), textarea, select")]
              .filter((el) => (el as HTMLElement).offsetParent)
              .map((el) => getComputedStyle(el).fontSize)
              .filter((s) => parseFloat(s) < 16),
          );
          expect(small, `fields on ${path}`).toEqual([]);
          const tiny = await page.evaluate(() => {
            const out: string[] = [];
            // The cells of the pixel grid are painted by dragging: their size is checked in bots-look.spec.ts.
            for (const el of document.querySelectorAll("button:not(.cell), a[href], summary, [role=option]")) {
              const r = el.getBoundingClientRect();
              if (r.width === 0 || r.height === 0) continue;
              const after = getComputedStyle(el, "::after");
              const tap = after.content !== "none" ? parseFloat(after.height) : 0;
              if (Math.max(r.height, tap) < 39.5 && !(el as HTMLElement).closest("p, li > span, .markdown"))
                out.push(`${el.tagName} ${(el.textContent ?? "").trim().slice(0, 20)} ${r.height}`);
            }
            return out;
          });
          expect(tiny, `touch targets on ${path}`).toEqual([]);
        }
      }
    }
  });
}
