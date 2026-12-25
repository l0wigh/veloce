// Measures of the chat screen, read in the page: what the tests compare with the mock-up.
import type { Locator, Page } from "@playwright/test";

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
  /** The computed style, the properties asked for. */
  css: Record<string, string>;
  scrollW: number;
  clientW: number;
}

export const PROPS = [
  "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
  "borderTopWidth", "borderRightWidth", "borderBottomWidth", "borderLeftWidth",
  "borderTopColor", "borderRightColor", "borderBottomColor", "borderLeftColor",
  "borderTopLeftRadius", "boxShadow", "backgroundColor", "backgroundImage", "color",
  "flexDirection", "flexWrap", "alignItems", "justifyContent", "marginLeft", "gap",
  "fontSize", "fontWeight", "transform", "whiteSpace", "textOverflow", "display", "maxWidth",
  "outlineStyle", "outlineWidth", "shapeRendering",
] as const;

/** The first element that matches `selector`, measured; `null` when there is none. */
export async function box(page: Page, selector: string, nth = 0): Promise<Box | null> {
  return page.evaluate(
    ([selector, nth, props]) => {
      const el = document.querySelectorAll(selector)[nth];
      if (!el) return null;
      const r = el.getBoundingClientRect();
      const cs = getComputedStyle(el);
      const css: Record<string, string> = {};
      for (const p of props) css[p] = (cs as unknown as Record<string, string>)[p];
      return {
        x: +r.x.toFixed(1),
        y: +r.y.toFixed(1),
        w: +r.width.toFixed(1),
        h: +r.height.toFixed(1),
        css,
        scrollW: el.scrollWidth,
        clientW: el.clientWidth,
      };
    },
    [selector, nth, PROPS] as const,
  );
}

export async function boxes(page: Page, selector: string): Promise<Box[]> {
  const n = await page.locator(selector).count();
  const out: Box[] = [];
  for (let i = 0; i < n; i++) {
    const b = await box(page, selector, i);
    if (b) out.push(b);
  }
  return out;
}

/** "rgba(16, 185, 129, 0.5)" → its four numbers. */
export function rgba(color: string): [number, number, number, number] {
  const m = color.match(/rgba?\(([^)]+)\)/);
  if (!m) throw new Error(`not a colour: ${color}`);
  const [r, g, b, a = 1] = m[1].split(/[ ,/]+/).filter(Boolean).map(Number);
  return [r, g, b, a];
}

export const px = (v: string) => parseFloat(v);

/** What a token gives once computed, as `property` of an element. */
export const token = (page: Page, value: string, property = "color") =>
  page.evaluate(
    ([value, property]) => {
      const probe = document.createElement("i");
      probe.style.setProperty(property, value);
      document.body.append(probe);
      const found = getComputedStyle(probe).getPropertyValue(property);
      probe.remove();
      return found;
    },
    [value, property],
  );

/** The key answers over 40px of height, its invisible tap area included. */
export const tappable = (key: Locator) =>
  key.evaluate((el) => {
    el.scrollIntoView({ block: "center" });
    const r = el.getBoundingClientRect();
    return [-19.5, 0, 19.5].every((d) => el.contains(document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2 + d)));
  });

/** Opens every folded "N actions" line of the thread. */
export async function openSteps(page: Page) {
  const closed = page.locator(".steps > button.summary[aria-expanded='false']");
  while (await closed.count()) await closed.first().click();
}
