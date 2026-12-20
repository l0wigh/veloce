import { describe, expect, it } from "vitest";
import { clampView, fitted, FIT, MAX_SCALE, pinch, TAP_SCALE, toggle, wheelScale, zoomTo, type View } from "./viewer";

const stage = { w: 1000, h: 800 };
const content = { w: 1000, h: 500 };
/** The point of the image (from its centre, unscaled) under a spot of the screen. */
const under = (v: View, p: { x: number; y: number }) => ({ x: (p.x - v.x) / v.scale, y: (p.y - v.y) / v.scale });

describe("viewer", () => {
  it("fits the image in the stage without enlarging past it", () => {
    expect(fitted({ w: 2000, h: 1000 }, stage)).toEqual({ w: 1000, h: 500 });
    expect(fitted({ w: 500, h: 1000 }, stage)).toEqual({ w: 400, h: 800 });
  });

  it("keeps the point under the cursor in place when zooming", () => {
    const at = { x: 120, y: -40 };
    const before = under(FIT, at);
    const view = zoomTo(FIT, 3, at, content, stage);
    expect(view.scale).toBe(3);
    expect(under(view, at).x).toBeCloseTo(before.x);
    expect(under(view, at).y).toBeCloseTo(before.y);
    // Again, from an enlarged view.
    const more = zoomTo(view, 5, { x: -200, y: 60 }, content, stage);
    expect(under(more, { x: -200, y: 60 }).x).toBeCloseTo(under(view, { x: -200, y: 60 }).x);
  });

  it("stays between fitted and 8×", () => {
    expect(zoomTo(FIT, 20, { x: 0, y: 0 }, content, stage).scale).toBe(MAX_SCALE);
    expect(zoomTo(FIT, 0.2, { x: 0, y: 0 }, content, stage).scale).toBe(1);
    expect(wheelScale(7.9, -500)).toBe(MAX_SCALE);
    expect(wheelScale(1.1, 500)).toBe(1);
    expect(wheelScale(2, -100)).toBeGreaterThan(2);
  });

  it("brings the image back into the screen", () => {
    // At 2×, the image is 2000 wide on a 1000 stage: 500 of play on each side.
    const view = clampView({ scale: 2, x: 9000, y: -9000 }, content, stage);
    expect(view.x).toBe(500);
    // 1000 high on 800: 100 of play.
    expect(view.y).toBe(-100);
    // Smaller than the stage on one axis: centred there.
    expect(clampView({ scale: 1, x: 300, y: 300 }, content, stage)).toEqual({ scale: 1, x: 0, y: 0 });
  });

  it("goes back to the centre when zoomed out", () => {
    const zoomed = zoomTo(FIT, 4, { x: 400, y: 200 }, content, stage);
    expect(zoomed.x).not.toBe(0);
    expect(zoomTo(zoomed, 1, { x: 400, y: 200 }, content, stage)).toEqual(FIT);
    expect(toggle(zoomed, { x: 0, y: 0 }, content, stage)).toEqual(FIT);
  });

  it("enlarges a double tap on its point, then returns", () => {
    const at = { x: 200, y: 100 };
    const view = toggle(FIT, at, content, stage);
    expect(view.scale).toBe(TAP_SCALE);
    expect(under(view, at).x).toBeCloseTo(200);
    expect(toggle(view, at, content, stage)).toEqual(FIT);
  });

  it("pinches around the middle of the fingers, and follows them", () => {
    const start = { view: FIT, a: { x: -100, y: 0 }, b: { x: 100, y: 0 } };
    // Fingers twice as far apart, same middle.
    const spread = pinch(start, { x: -200, y: 0 }, { x: 200, y: 0 }, content, stage);
    expect(spread.scale).toBe(2);
    expect(under(spread, { x: 0, y: 0 })).toEqual({ x: 0, y: 0 });
    // Same distance, the middle moved: the image is carried along, within bounds.
    const moved = pinch(
      { view: spread, a: { x: -100, y: 0 }, b: { x: 100, y: 0 } },
      { x: -50, y: 0 },
      { x: 150, y: 0 },
      content,
      stage,
    );
    expect(moved.scale).toBe(2);
    expect(moved.x).toBe(spread.x + 50);
    // Far too wide: bounded.
    expect(pinch(start, { x: -5000, y: 0 }, { x: 5000, y: 0 }, content, stage).scale).toBe(MAX_SCALE);
    expect(pinch(start, { x: -1, y: 0 }, { x: 1, y: 0 }, content, stage)).toEqual(FIT);
  });
});
