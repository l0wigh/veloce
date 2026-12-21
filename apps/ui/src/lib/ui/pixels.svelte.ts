// Pixel art stays sharp only when each cell is a whole number of screen
// (device) pixels and starts on one. The screen's ratio changes with the zoom
// and the phone, so the sizes follow it.

const win = typeof window === "undefined" ? undefined : window;
let ratio = $state(win?.devicePixelRatio || 1);

/** Follows the zoom: a media query on the current ratio fires when it changes. */
function watch() {
  if (!win?.matchMedia) return;
  win
    .matchMedia(`(resolution: ${ratio}dppx)`)
    .addEventListener(
      "change",
      () => {
        ratio = win.devicePixelRatio || 1;
        watch();
      },
      { once: true },
    );
}
watch();

/** The device pixels per CSS pixel, kept up to date. */
export const screen = {
  get ratio() {
    return ratio;
  },
};

/**
 * The CSS size closest to `size` where each of the `cells` is a whole number of
 * device pixels. It may grow by `grow` at most (a third by default), else it
 * shrinks. Pass 1 where it sits in a frame and must keep its margin.
 */
export function crisp(size: number, cells: number, dpr = ratio, grow = 1.35): number {
  const wanted = (size * dpr) / cells;
  let per = Math.max(1, Math.round(wanted));
  if (per * cells > size * dpr * grow + 1e-9) per = Math.max(1, Math.floor(wanted));
  return (per * cells) / dpr;
}

/**
 * An action: moves the element by less than a pixel so that its top-left
 * corner falls on a device pixel. Done again when its parent changes size or
 * the window does (zoom included).
 */
export function snap(node: HTMLElement | SVGElement) {
  if (!win) return {};
  let frame = 0;
  const fix = () => {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(() => {
      node.style.translate = "";
      const r = node.getBoundingClientRect();
      const d = win.devicePixelRatio || 1;
      const dx = Math.round(r.left * d) / d - r.left;
      const dy = Math.round(r.top * d) / d - r.top;
      if (Math.abs(dx) > 0.01 || Math.abs(dy) > 0.01) node.style.translate = `${dx}px ${dy}px`;
    });
  };
  fix();
  const ro = typeof ResizeObserver === "undefined" ? undefined : new ResizeObserver(fix);
  if (node.parentElement) ro?.observe(node.parentElement);
  win.addEventListener("resize", fix);
  return {
    destroy() {
      cancelAnimationFrame(frame);
      ro?.disconnect();
      win.removeEventListener("resize", fix);
    },
  };
}
