<script lang="ts">
  // As an image, the SVG cannot run anything and needs no `innerHTML`.
  let { svg, label, size = 240 }: { svg: string; label: string; size?: number } = $props();
</script>

<img src="data:image/svg+xml;charset=utf-8,{encodeURIComponent(svg)}" alt={label} width={size} height={size} />

<style>
  img {
    display: block;
    max-width: 100%;
    height: auto;
    /* A code is read dark on light, whatever the theme. */
    background: white;
    border-radius: var(--v-radius-sm);
    padding: var(--v-space-2);
  }
</style>
