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
