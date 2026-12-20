<script lang="ts" module>
  export interface ViewerImage {
    id: string;
    name: string;
    caption?: string;
  }
</script>

<script lang="ts">
  import { attachmentUrl } from "../files/upload";
  import Button from "./Button.svelte";
  import PixelIcon from "./PixelIcon.svelte";
  import { t } from "./messages";
  import { clampView, fitted, FIT, MIN_SCALE, pinch, toggle, wheelScale, zoomTo } from "./viewer";
  import type { Point, Size, View } from "./viewer";

  /**
   * Full-screen viewer of the images of a conversation, from `start`. `onclose`
   * gets the id of the image that was on screen, to give the focus back to it.
   */
  let {
    images,
    start,
    onclose,
  }: { images: ViewerImage[]; start: string; onclose: (shown: string) => void } = $props();

  // svelte-ignore state_referenced_locally
  let current = $state(start); // the image where it opened; then it moves by itself
  const index = $derived(Math.max(0, images.findIndex((i) => i.id === current)));
  const image = $derived(images[index]);

  let stageW = $state(0);
  let stageH = $state(0);
  let natural = $state<Size>({ w: 0, h: 0 });
  const stage = $derived<Size>({ w: stageW, h: stageH });
  const content = $derived(fitted(natural, stage));

  let view = $state<View>(FIT);
  /** The image follows a finger that has not decided anything yet (swipe, pull down). */
  let pull = $state<Point>({ x: 0, y: 0 });
  /** A move that animates (double tap, keys); never a drag or the wheel. */
  let smooth = $state(false);

  const transform = $derived(
    `translate(${view.x + pull.x}px, ${view.y + pull.y}px) scale(${view.scale})`,
  );

  function go(step: number) {
    const next = images[index + step];
    if (!next) return;
    current = next.id;
    natural = { w: 0, h: 0 };
    view = FIT;
    pull = { x: 0, y: 0 };
  }

  // ── The history: Back closes the viewer and stays in the conversation. ──
  // One entry is added on opening. A normal closing removes it with `history.back()`,
  // and it is the `popstate` that follows which closes: one path for both.
  const TOKEN = "veloce-viewer";
  let entry = false;
  function close() {
    if (entry && history.state?.[TOKEN]) history.back();
    else finish();
  }
  function finish() {
    entry = false;
    onclose(current);
  }
  function popped() {
    if (entry) finish();
  }
  $effect(() => {
    history.pushState({ [TOKEN]: true }, "");
    entry = true;
    addEventListener("popstate", popped);
    return () => {
      removeEventListener("popstate", popped);
      // Left some other way (the page changed under it): the entry is still ours to remove.
      if (entry && history.state?.[TOKEN]) history.back();
    };
  });

  const show = (dialog: HTMLDialogElement) => {
    dialog.showModal();
    return () => dialog.close();
  };

  /** The stage takes the wheel for itself: a listener that may cancel it. */
  const wheel = (node: HTMLElement) => {
    const on = (e: WheelEvent) => {
      e.preventDefault();
      smooth = false;
      const r = node.getBoundingClientRect();
      view = zoomTo(view, wheelScale(view.scale, e.deltaY, e.deltaMode), around(e, r), content, stage);
    };
    node.addEventListener("wheel", on, { passive: false });
    return () => node.removeEventListener("wheel", on);
  };

  const around = (e: { clientX: number; clientY: number }, r: DOMRect): Point => ({
    x: e.clientX - r.left - r.width / 2,
    y: e.clientY - r.top - r.height / 2,
  });

  // ── Pointers: one finger or the mouse moves, two fingers pinch. ──
  const down = new Map<number, Point>();
  let gesture: { view: View; a: Point; b: Point } | undefined;
  let drag: { from: Point; at: number; moved: boolean; last: Point } | undefined;
  let lastTap: { at: number; point: Point } | undefined;
  const TAP_MS = 350;
  const TAP_DISTANCE = 40;
  const SLOP = 10;

  function two(): [Point, Point] {
    const [a, b] = [...down.values()];
    return [a, b];
  }
  function onDown(e: PointerEvent) {
    if (e.pointerType === "mouse" && e.button !== 0) return;
    // The step keys sit on the stage: they keep their own clicks.
    if ((e.target as HTMLElement).closest("button")) return;
    const node = e.currentTarget as HTMLElement;
    node.setPointerCapture(e.pointerId);
    smooth = false;
    down.set(e.pointerId, around(e, node.getBoundingClientRect()));
    if (down.size === 2) {
      const [a, b] = two();
      gesture = { view, a, b };
      drag = undefined;
      pull = { x: 0, y: 0 };
    } else if (down.size === 1) {
      const point = [...down.values()][0];
      drag = { from: point, at: e.timeStamp, moved: false, last: point };
    }
  }
  function onMove(e: PointerEvent) {
    if (!down.has(e.pointerId)) return;
    const point = around(e, (e.currentTarget as HTMLElement).getBoundingClientRect());
    down.set(e.pointerId, point);
    if (down.size === 2 && gesture) {
      const [a, b] = two();
      view = pinch(gesture, a, b, content, stage);
      return;
    }
    if (!drag || down.size !== 1) return;
    if (!drag.moved && Math.hypot(point.x - drag.from.x, point.y - drag.from.y) < SLOP) return;
    drag.moved = true;
    if (view.scale > MIN_SCALE) {
      view = clampView(
        { ...view, x: view.x + point.x - drag.last.x, y: view.y + point.y - drag.last.y },
        content,
        stage,
      );
    } else {
      // Fitted: the image follows the finger along one axis, down or sideways.
      const dx = point.x - drag.from.x;
      const dy = point.y - drag.from.y;
      pull = Math.abs(dx) > Math.abs(dy) ? { x: dx, y: 0 } : { x: 0, y: Math.max(0, dy) };
    }
    drag.last = point;
  }
  function onUp(e: PointerEvent) {
    const point = down.get(e.pointerId);
    if (!point) return;
    down.delete(e.pointerId);
    if (gesture) {
      // A finger is left after a pinch: it moves the image from where it is now.
      if (down.size === 1) {
        const rest = [...down.values()][0];
        drag = { from: rest, at: e.timeStamp, moved: true, last: rest };
      }
      if (down.size === 0) gesture = undefined;
      return;
    }
    if (down.size > 0 || !drag) return;
    const { from, at, moved } = drag;
    drag = undefined;
    const pulled = pull;
    pull = { x: 0, y: 0 };
    if (e.type === "pointercancel") return;
    if (!moved) {
      if (e.timeStamp - at > TAP_MS) return;
      const previous = lastTap;
      if (
        previous &&
        e.timeStamp - previous.at < TAP_MS &&
        Math.hypot(point.x - previous.point.x, point.y - previous.point.y) < TAP_DISTANCE
      ) {
        lastTap = undefined;
        smooth = true;
        view = toggle(view, point, content, stage);
      } else {
        lastTap = { at: e.timeStamp, point };
      }
      return;
    }
    if (view.scale > MIN_SCALE) return;
    const dx = point.x - from.x;
    const dy = point.y - from.y;
    smooth = true;
    if (pulled.y > 0 && dy > 100) close();
    else if (pulled.x !== 0 && Math.abs(dx) > 60) go(dx < 0 ? 1 : -1);
  }

  function zoomBy(factor: number) {
    smooth = true;
    view = zoomTo(view, view.scale * factor, { x: 0, y: 0 }, content, stage);
  }
  function onKey(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    if (e.key === "+" || e.key === "=") zoomBy(1.5);
    else if (e.key === "-" || e.key === "_") zoomBy(1 / 1.5);
    else if (e.key === "0") {
      smooth = true;
      view = FIT;
    } else if (e.key === "ArrowLeft") go(-1);
    else if (e.key === "ArrowRight") go(1);
    else return;
    e.preventDefault();
  }
</script>

<dialog
  {@attach show}
  aria-label={image.name}
  oncancel={(e) => {
    e.preventDefault();
    close();
  }}
  onkeydown={onKey}
>
  <header>
    <h2>{image.name}</h2>
    {#if images.length > 1}
      <span class="muted" aria-label={t("viewer_position", { n: index + 1, total: images.length })}>
        {index + 1}/{images.length}
      </span>
    {/if}
    <span class="zoom" role="status" aria-label={t("viewer_zoom")}>{Math.round(view.scale * 100)} %</span>
    <Button small href={attachmentUrl(image.id, image.name)} download={image.name}>{t("viewer_download")}</Button>
    <Button icon aria-label={t("close")} title={t("close")} onclick={close}>
      <PixelIcon name="close" />
    </Button>
  </header>

  <div
    class="stage"
    bind:clientWidth={stageW}
    bind:clientHeight={stageH}
    {@attach wheel}
    onpointerdown={onDown}
    onpointermove={onMove}
    onpointerup={onUp}
    onpointercancel={onUp}
    role="presentation"
  >
    {#key image.id}
      <img
        src={attachmentUrl(image.id)}
        alt={image.caption ?? image.name}
        draggable="false"
        class:smooth
        style:transform
        onload={(e) => {
          const img = e.currentTarget as HTMLImageElement;
          natural = { w: img.naturalWidth, h: img.naturalHeight };
        }}
      />
    {/key}
    {#if images.length > 1}
      <div class="steps">
        <Button icon aria-label={t("viewer_previous")} title={t("viewer_previous")} disabled={index === 0} onclick={() => go(-1)}>
          <PixelIcon name="back" />
        </Button>
        <Button icon aria-label={t("viewer_next")} title={t("viewer_next")} disabled={index === images.length - 1} onclick={() => go(1)}>
          <span class="flip"><PixelIcon name="back" /></span>
        </Button>
      </div>
    {/if}
  </div>

  {#if image.caption}<p class="caption">{image.caption}</p>{/if}
</dialog>

<style>
  /* A dark room whatever the theme: the picture is what counts. */
  dialog {
    width: 100dvw;
    height: 100dvh;
    max-width: none;
    max-height: none;
    margin: 0;
    padding: 0;
    border: 0;
    background: rgb(8 9 12 / 0.97);
    color: #e8eaee;
    overflow: hidden;
    overscroll-behavior: contain;
  }
  dialog[open] {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
  }
  dialog::backdrop {
    background: #000;
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-3);
    background: rgb(0 0 0 / 0.4);
  }
  h2 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: var(--text-sm);
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .zoom,
  .muted {
    color: #aab0bb;
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .stage {
    position: relative;
    min-height: 0;
    overflow: hidden;
    /* Only here: the page behind keeps its own gestures. */
    touch-action: none;
    overscroll-behavior: contain;
    user-select: none;
    cursor: grab;
  }
  img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: contain;
    transform-origin: center;
    will-change: transform;
    -webkit-user-drag: none;
  }
  /* Reduced motion is switched off for the whole page in app.css. */
  img.smooth {
    transition: transform var(--dur-fast, 150ms) ease-out;
  }
  .steps {
    position: absolute;
    inset-inline: var(--space-3);
    top: 50%;
    display: flex;
    justify-content: space-between;
    pointer-events: none;
  }
  .steps :global(.key) {
    pointer-events: auto;
  }
  .flip {
    display: inline-flex;
    transform: scaleX(-1);
  }
  .caption {
    margin: 0;
    padding: var(--space-2) var(--space-4);
    background: rgb(0 0 0 / 0.55);
    font-size: var(--text-sm);
    text-align: center;
    overflow-wrap: anywhere;
    max-height: 25dvh;
    overflow-y: auto;
  }
</style>
