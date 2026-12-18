<script lang="ts">
  // Five small lights, `level` of them on (0 to 5). Without a level ("Automatic"):
  // the glyph of four squares, two of them dim.
  let { level, label }: { level?: number; label?: string } = $props();
  const on = $derived(Math.max(0, Math.min(5, Math.round(level ?? 0))));
</script>

<span
  class="gauge"
  class:auto={level === undefined}
  role={label ? "img" : undefined}
  aria-label={label}
  aria-hidden={label ? undefined : "true"}
>
  {#if level === undefined}
    <span class="diode on"></span><span class="diode on dim"></span><span class="diode on dim"></span><span class="diode on"></span>
  {:else}
    {#each [0, 1, 2, 3, 4] as i (i)}
      <span class="diode" class:on={i < on}></span>
    {/each}
  {/if}
</span>

<style>
  .gauge {
    display: inline-flex;
    align-items: center;
    gap: var(--diode-gap);
    flex-shrink: 0;
  }
  .auto {
    display: inline-grid;
    grid-template-columns: repeat(2, var(--diode-size));
    gap: calc(var(--diode-gap) * 0.75);
  }
  .diode {
    display: block;
    width: var(--diode-size);
    height: var(--diode-size);
    border-radius: 1px;
    background: var(--diode-off);
  }
  .on {
    background: var(--accent);
  }
  .dim {
    opacity: 0.35;
  }
</style>
