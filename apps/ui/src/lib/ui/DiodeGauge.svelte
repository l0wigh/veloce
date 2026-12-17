<script lang="ts">
  // Five small lights, `level` of them on (0 to 5).
  let { level, label }: { level: number; label?: string } = $props();
  const on = $derived(Math.max(0, Math.min(5, Math.round(level))));
</script>

<span class="gauge" role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : "true"}>
  {#each [0, 1, 2, 3, 4] as i (i)}
    <span class="diode" class:on={i < on}></span>
  {/each}
</span>

<style>
  .gauge {
    display: inline-flex;
    align-items: center;
    gap: var(--diode-gap);
    flex-shrink: 0;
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
</style>
