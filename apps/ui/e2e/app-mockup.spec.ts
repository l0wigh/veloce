// The whole app against its tokens (src/lib/theme/tokens.css): flat keys, surfaces and
// filets, the tab bar of a phone, the logo, every page, in dark and light.
import type { Locator, Page } from "@playwright/test";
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

/** The colours of the tokens, as the browser computes them in the current theme. */
const colors = <K extends string>(page: Page, ...names: K[]) =>
  page.evaluate((names) => {
    const probe = document.body.appendChild(document.createElement("i"));
    const out = names.map((name) => {
      probe.style.color = `var(${name})`;
      return [name, getComputedStyle(probe).color];
    });
    probe.remove();
    return Object.fromEntries(out);
  }, names) as Promise<Record<K, string>>;
/** A length of the tokens, as written there. */
const token = (page: Page, name: string) =>
  page.evaluate((n) => getComputedStyle(document.documentElement).getPropertyValue(n).trim(), name);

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
  primary: ["--key-primary-bg", "--key-primary-border", "--on-accent", "--key-primary-bg-hover"],
  standard: ["--key-bg", "--key-border", "--key-text", "--key-bg-hover"],
  danger: ["--key-danger-bg", "--key-danger-border", "--on-danger", "--key-danger-bg-hover"],
} as const;

async function install(veloce: { install: (b: Record<string, string>) => Promise<void> }) {
  await veloce.install({ atlas: bot("atlas"), careful: bot("careful", "strict") });
}

// ---------------------------------------------------------------- keys, surfaces
test("keys: primary, standard, danger — flat, 32px, and nothing moves on hover nor when pressed", async ({
  veloce,
  browsers,
}) => {
  test.setTimeout(90_000);
  await install(veloce);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await page.goto("/");
  const primary = page.getByRole("button", { name: /^\+ New/ });
  await expect(primary).toBeVisible();
  const dialog = page.getByRole("dialog");
  const cancel = dialog.getByRole("button", { name: "Cancel" });
  const danger = dialog.getByRole("button", { name: "Delete" });

  const measure = (key: Locator) =>
    key.evaluate((el) => {
      const s = getComputedStyle(el);
      const r = el.getBoundingClientRect();
      return {
        bg: s.backgroundColor, border: s.borderTopColor, text: s.color, image: s.backgroundImage,
        shadow: s.boxShadow, transform: s.transform, radius: s.borderTopLeftRadius,
        x: r.x, y: r.y, w: r.width, h: r.height,
      };
    });
  /** At rest, under the mouse, then pressed: only the background changes. */
  async function check(kind: keyof typeof KEY, key: Locator) {
    const [bg, border, text, hover] = KEY[kind];
    for (const name of THEMES) {
      await theme(page, name);
      await page.mouse.move(0, 0);
      await settle(page);
      const c = await colors(page, bg, border, text, hover);
      const rest = await measure(key);
      expect(rest, `${kind} ${name}`).toMatchObject({
        bg: c[bg], border: c[border], text: c[text],
        image: "none", shadow: "none", transform: "none", radius: await token(page, "--radius-sm"),
      });
      expect(rest.h, `${kind} ${name}`).toBe(32);
      const over = { ...rest, bg: c[hover] };
      await key.hover();
      await settle(page);
      expect(await measure(key), `${kind} ${name}, hover`).toEqual(over);
      await page.mouse.down();
      await settle(page);
      expect(await measure(key), `${kind} ${name}, pressed`).toEqual(over);
      // Released beside the key: not a click.
      await page.mouse.move(rest.x + rest.w / 2, rest.y - 6);
      await page.mouse.up();
      await expect(key).toBeVisible();
    }
  }
  await check("primary", primary);
  await page.getByRole("button", { name: /Delete/ }).first().click();
  await expect(danger).toBeVisible();
  await check("danger", danger);
  await check("standard", cancel);
});

test("surfaces and filets come from the tokens, no aggressive outline in the dark", async ({ veloce, browsers }) => {
  await install(veloce);
  const page = await browsers.paired(DESKTOP);
  await newConversation(page, "atlas");
  await page.goto("/");
  await expect(page.locator("main li").first()).toBeVisible();
  const css = (sel: string, prop: "backgroundColor" | "borderRightColor" | "borderBottomColor" | "boxShadow") =>
    page.locator(sel).first().evaluate((el, p) => getComputedStyle(el)[p as "backgroundColor"], prop);
  for (const name of THEMES) {
    await theme(page, name);
    await settle(page);
    const c = await colors(page, "--canvas", "--surface", "--border");
    expect(c["--canvas"]).not.toBe(c["--surface"]);
    expect(await css(".shell", "backgroundColor")).toBe(c["--canvas"]);
    expect(await css("main", "backgroundColor")).toBe(c["--canvas"]);
    expect(await css("main", "boxShadow")).toBe("none");
    // The sidebar is one step off the panel, behind a filet.
    expect(await css(".shell > nav", "backgroundColor")).toBe(c["--surface"]);
    expect(await css(".shell > nav", "borderRightColor")).toBe(c["--border"]);
    // A flat list: a filet under each row, no card.
    expect(await css("main li", "backgroundColor")).toBe("rgba(0, 0, 0, 0)");
    expect(await css("main li", "borderBottomColor")).toBe(c["--border"]);
    expect(await css("main li", "boxShadow")).toBe("none");
  }
  // No visible element draws a light border at more than 16% white on the list page.
  await theme(page, "nocturne");
  await settle(page);
  const loud = await page.evaluate(() =>
    [...document.querySelectorAll("*")].flatMap((el) => {
      const s = getComputedStyle(el);
      return (["Top", "Right", "Bottom", "Left"] as const).flatMap((side) => {
        if (s[`border${side}Width`] === "0px" || s[`border${side}Style`] === "none") return [];
        const m = s[`border${side}Color`].match(/rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)/);
        if (!m) return [];
        const [r, g, b] = [+m[1], +m[2], +m[3]];
        const a = m[4] === undefined ? 1 : +m[4];
        return r > 200 && g > 200 && b > 200 && a > 0.16 ? [`${el.tagName}.${el.className} ${side}`] : [];
      });
    }),
  );
  expect(loud).toEqual([]);
});

// ---------------------------------------------------------------- the tab bar of a phone
test("phone: the tab bar stuck at the bottom, its tabs, the amber dot, room for the content, the header keys", async ({
  veloce,
  browsers,
}) => {
  test.setTimeout(120_000);
  await install(veloce);
  const page = await browsers.paired(PHONE);
  await page.setViewportSize(SIZES.phone);
  for (let i = 0; i < 9; i++) await newConversation(page, "atlas");
  await page.goto("/");
  await expect(page.locator("nav ul")).toBeVisible();

  for (const name of THEMES) {
    await theme(page, name);
    await settle(page);
    const c = await colors(page, "--canvas", "--border", "--accent-soft", "--accent-text", "--text-2");
    // From edge to edge, 54px under a filet, flat.
    const bar = (await box(page, "nav"))!;
    near(bar.x, 0);
    near(bar.w, 390);
    near(bar.y + bar.h, 780);
    near(bar.h, 55);
    near((await box(page, "nav ul"))!.h, 54);
    expect(bar.css.backgroundColor).toBe(c["--canvas"]);
    expect(bar.css.borderTopWidth).toBe("1px");
    expect(bar.css.borderTopColor).toBe(c["--border"]);
    expect(bar.css.borderTopLeftRadius).toBe("0px");
    expect(bar.css.boxShadow).toBe("none");
    expect(bar.css.backgroundImage).toBe("none");

    const tabs = page.locator("nav li a");
    await expect(tabs).toHaveCount(5);
    // Only the current tab shows its name.
    await expect(page.locator("nav li .label:visible")).toHaveText(["Chats"]);
    const all = await tabs.evaluateAll((links) =>
      links.map((a) => {
        const r = a.getBoundingClientRect();
        const s = getComputedStyle(a);
        return { left: r.left, right: r.right, top: r.top, bottom: r.bottom, bg: s.backgroundColor, color: s.color };
      }),
    );
    for (const [i, tab] of all.entries()) {
      expect(tab.right - tab.left).toBeGreaterThanOrEqual(44);
      expect(tab.bottom - tab.top).toBeGreaterThanOrEqual(44);
      // Inside the bar, and never over the next one.
      expect(tab.top).toBeGreaterThanOrEqual(bar.y);
      expect(tab.bottom).toBeLessThanOrEqual(780);
      expect(tab.left).toBeGreaterThanOrEqual(i ? all[i - 1].right : 0);
      expect(tab.right).toBeLessThanOrEqual(390);
      expect([tab.bg, tab.color]).toEqual(
        i === 1 ? [c["--accent-soft"], c["--accent-text"]] : ["rgba(0, 0, 0, 0)", c["--text-2"]],
      );
    }
    const icons = await page.locator("nav li .pix svg").evaluateAll((svgs) =>
      svgs.map((s) => [s.getBoundingClientRect().width, s.getBoundingClientRect().height]),
    );
    expect(icons).toEqual([1, 2, 3, 4, 5].map(() => [16, 16]));
  }

  // The content ends above the bar, and its last row shows whole.
  const scroll = (await box(page, ".scroll"))!;
  const barTop = (await box(page, "nav"))!.y;
  near(scroll.y + scroll.h, barTop);
  near(px(scroll.css.paddingLeft), 16);
  const header = (await box(page, "header"))!;
  near(header.y, 0);
  near(header.h, 48);
  near(scroll.y, header.y + header.h);
  expect(await page.locator(".scroll").evaluate((el) => el.scrollHeight > el.clientHeight)).toBe(true);
  await page.locator(".scroll").evaluate((el) => (el.scrollTop = el.scrollHeight));
  const lastDelete = page.getByRole("button", { name: /Delete/ }).last();
  const bottom = (await lastDelete.boundingBox())!;
  expect(bottom.y + bottom.height).toBeLessThanOrEqual(barTop);
  await expect(page.getByRole("button", { name: /Rename/ }).last()).toBeInViewport({ ratio: 1 });

  // The header: the logo on the left, "+ New" on the right, centred; 40px for a finger.
  const logo = page.locator("header svg[viewBox='0 0 100 100']");
  const add = page.locator("header .key.primary");
  {
    const b = (await add.boundingBox())!;
    near(b.y + b.height / 2, header.y + header.h / 2, 1);
    expect(b.x).toBeGreaterThanOrEqual(12);
    expect(b.x + b.width).toBeLessThanOrEqual(390 - 12);
    const tap = await add.evaluate((el) => {
      const s = getComputedStyle(el, "::after");
      return [parseFloat(s.width), parseFloat(s.height)];
    });
    expect(Math.min(...tap)).toBeGreaterThanOrEqual(40);
  }
  expect((await add.boundingBox())!.height).toBe(32);
  await expect(logo).toHaveCount(1);
  expect((await logo.boundingBox())!.x).toBeLessThan((await page.getByRole("heading", { level: 1 }).boundingBox())!.x);

  // The amber dot: a request waits.
  await newConversation(page, "careful");
  await say(page, "careful", write("notes.txt", "hello"));
  await expect(page.getByRole("button", { name: "Look at the request" })).toBeVisible();
  await page.goto("/");
  const dot = await page.locator("nav li .dot").first().evaluate((el) => {
    const s = getComputedStyle(el);
    return { w: s.width, h: s.height, bg: s.backgroundColor, r: s.borderTopLeftRadius };
  });
  expect(dot).toEqual({ w: "6px", h: "6px", bg: (await colors(page, "--accent-warn"))["--accent-warn"], r: "50%" });
});

test("phone: no side menu, whatever the page; the sidebar starts at 800px", async ({ veloce, browsers }) => {
  await install(veloce);
  const page = await browsers.paired(PHONE);
  await newConversation(page, "atlas");
  const side = page.locator(".shell > nav .island.bottom");
  for (const path of ["/", "/overview", "/bots", "/cron", "/settings"]) {
    await page.goto(path);
    await expect(page.locator("nav ul")).toBeVisible();
    await expect(page.getByRole("button", { name: /menu/i })).toHaveCount(0);
    await expect(side).toBeHidden();
  }
  await page.setViewportSize({ width: 799, height: 780 });
  await expect(side).toBeHidden();
  await page.setViewportSize({ width: 800, height: 780 });
  await expect(side).toBeVisible();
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
