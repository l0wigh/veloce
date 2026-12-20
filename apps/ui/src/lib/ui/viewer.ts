// The arithmetic of the image viewer, apart from the page so that it can be tested.
//
// The image is drawn fitted in the stage, then moved by `translate(x, y)` and
// enlarged by `scale(s)` around the centre of the stage. Points are given from
// that centre, in pixels of the screen.

export interface Size {
  w: number;
  h: number;
}
export interface Point {
  x: number;
  y: number;
}
export interface View {
  scale: number;
  x: number;
  y: number;
}

/** The image as it first appears: fitted in the stage. */
export const FIT: View = { scale: 1, x: 0, y: 0 };
export const MIN_SCALE = 1;
export const MAX_SCALE = 8;
/** What a double tap, or a double click, enlarges to. */
export const TAP_SCALE = 2.5;

/** The size of the image once fitted in the stage (never enlarged past the stage). */
export function fitted(natural: Size, stage: Size): Size {
  if (natural.w <= 0 || natural.h <= 0 || stage.w <= 0 || stage.h <= 0) return stage;
  const k = Math.min(stage.w / natural.w, stage.h / natural.h);
  return { w: natural.w * k, h: natural.h * k };
}

const between = (value: number, low: number, high: number) => Math.min(high, Math.max(low, value));

export const clampScale = (scale: number) => between(scale, MIN_SCALE, MAX_SCALE);

/** The image never leaves the stage: no more than its own edge can be pulled in. */
export function clampView(view: View, content: Size, stage: Size): View {
  const scale = clampScale(view.scale);
  // Smaller than the stage on one axis: it stays centred on it.
  const reachX = Math.max(0, (content.w * scale - stage.w) / 2);
  const reachY = Math.max(0, (content.h * scale - stage.h) / 2);
  return { scale, x: between(view.x, -reachX, reachX), y: between(view.y, -reachY, reachY) };
}

/** Changes the scale, the point `at` of the image staying under the same spot of the screen. */
export function zoomTo(view: View, scale: number, at: Point, content: Size, stage: Size): View {
  const next = clampScale(scale);
  const k = next / view.scale;
  return clampView({ scale: next, x: at.x - (at.x - view.x) * k, y: at.y - (at.y - view.y) * k }, content, stage);
}

/** What the fingers of a pinch give: two points at the start, two now. */
export function pinch(
  start: { view: View; a: Point; b: Point },
  a: Point,
  b: Point,
  content: Size,
  stage: Size,
): View {
  const before = Math.hypot(start.b.x - start.a.x, start.b.y - start.a.y);
  const now = Math.hypot(b.x - a.x, b.y - a.y);
  const scale = clampScale(before > 0 ? start.view.scale * (now / before) : start.view.scale);
  // The point of the image that was between the fingers follows their middle.
  const from = { x: (start.a.x + start.b.x) / 2, y: (start.a.y + start.b.y) / 2 };
  const to = { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 };
  const k = scale / start.view.scale;
  return clampView(
    { scale, x: to.x - (from.x - start.view.x) * k, y: to.y - (from.y - start.view.y) * k },
    content,
    stage,
  );
}

/** A double tap: fitted → enlarged at the point; enlarged → fitted. */
export function toggle(view: View, at: Point, content: Size, stage: Size): View {
  return view.scale > MIN_SCALE * 1.05 ? FIT : zoomTo(view, TAP_SCALE, at, content, stage);
}

/** The new scale for a turn of the wheel (`mode` is `WheelEvent.deltaMode`). */
export function wheelScale(scale: number, delta: number, mode = 0): number {
  const pixels = mode === 1 ? delta * 16 : mode === 2 ? delta * 400 : delta;
  return clampScale(scale * Math.exp(-pixels * 0.0015));
}
