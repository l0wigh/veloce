<script module lang="ts">
  // 16×16 grids drawn with squares, as in the mock-up. Colour: `currentColor`.
  type Rect = [x: number, y: number, w: number, h: number];
  const shapes = {
    copy: [
      [5, 2, 8, 2],
      [5, 10, 8, 2],
      [5, 4, 2, 6],
      [11, 4, 2, 6],
      [3, 6, 2, 8],
      [5, 12, 6, 2],
    ],
    ok: [
      [3, 8, 2, 2],
      [5, 10, 2, 2],
      [7, 8, 2, 2],
      [9, 6, 2, 2],
      [11, 4, 2, 2],
    ],
    plus: [
      [7, 3, 2, 10],
      [3, 7, 10, 2],
    ],
    close: [
      [3, 3, 2, 2],
      [5, 5, 2, 2],
      [7, 7, 2, 2],
      [9, 9, 2, 2],
      [11, 11, 2, 2],
      [11, 3, 2, 2],
      [9, 5, 2, 2],
      [5, 9, 2, 2],
      [3, 11, 2, 2],
    ],
    send: [
      [7, 2, 2, 2],
      [5, 4, 2, 2],
      [9, 4, 2, 2],
      [3, 6, 2, 2],
      [11, 6, 2, 2],
      [7, 6, 2, 8],
    ],
    stop: [[4, 4, 8, 8]],
    back: [
      [2, 7, 2, 2],
      [4, 5, 2, 2],
      [4, 9, 2, 2],
      [6, 3, 2, 2],
      [6, 11, 2, 2],
      [4, 7, 10, 2],
    ],
    down: [
      [7, 2, 2, 8],
      [3, 8, 2, 2],
      [11, 8, 2, 2],
      [5, 10, 2, 2],
      [9, 10, 2, 2],
      [7, 12, 2, 2],
    ],
    expand: [
      [7, 4, 2, 2],
      [5, 6, 2, 2],
      [9, 6, 2, 2],
      [3, 8, 2, 2],
      [11, 8, 2, 2],
    ],
    collapse: [
      [3, 5, 2, 2],
      [11, 5, 2, 2],
      [5, 7, 2, 2],
      [9, 7, 2, 2],
      [7, 9, 2, 2],
    ],
    clip: [
      [6, 2, 4, 2],
      [4, 4, 2, 8],
      [10, 4, 2, 8],
      [6, 12, 4, 2],
      [7, 5, 2, 5],
    ],
  } satisfies Record<string, Rect[]>;
  export type PixelIconName = keyof typeof shapes;
</script>

<script lang="ts">
  let { name }: { name: PixelIconName } = $props();
</script>

<svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
  {#each shapes[name] as [x, y, w, h], i (i)}
    <rect {x} {y} width={w} height={h} fill={name === "ok" ? "var(--accent)" : "currentColor"} />
  {/each}
</svg>

<style>
  svg {
    display: block;
    flex-shrink: 0;
    image-rendering: pixelated;
    shape-rendering: crispEdges;
  }
</style>
