<script lang="ts">
  import type { QuotaWindow } from "../proto/QuotaWindow";
  import { finitePercent, quotaCells, quotaTone } from "../quota";
  import { crisp, snap } from "../ui/pixels.svelte";

  let {
    window,
    label,
    compact = false,
  }: { window: QuotaWindow; label: string; compact?: boolean } = $props();

  const cells = 20;
  const used = $derived(finitePercent(window.used_percent));
  const filled = $derived(quotaCells(window.used_percent, cells));
  const size = $derived(crisp(compact ? 80 : 160, cells, undefined, 1.1));
  const tone = $derived(quotaTone(window.used_percent));
  const percent = $derived(used === null ? "—" : `${Math.round(used)} %`);
  const description = $derived(`${label} : ${percent}`);
</script>

<div class="quota" class:compact data-tone={tone}>
  <svg use:snap width={size} height={crisp(compact ? 10 : 14, 2, undefined, 1.1)} viewBox="0 0 20 2" role="img" aria-label={description}>
    {#each Array(cells) as _, i (i)}
      <rect x={i} y="0" width="0.8" height="2" class:filled={filled !== null && i < filled} class="cell" />
    {/each}
  </svg>
  <span class="value">{percent}</span>
</div>

<style>
  .quota {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    color: var(--accent);
  }
  .quota[data-tone="warn"] {
    color: var(--accent-warn);
  }
  .quota[data-tone="danger"] {
    color: var(--danger);
  }
  .quota[data-tone="unavailable"] {
    color: var(--text-2);
  }
  svg {
    display: block;
    flex: none;
    overflow: visible;
    image-rendering: pixelated;
    shape-rendering: crispEdges;
  }
  .cell {
    fill: var(--diode-off);
  }
  .filled {
    fill: currentColor;
  }
  .value {
    min-width: 4ch;
    color: var(--text-1);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }
  [data-tone="unavailable"] .value {
    color: var(--text-2);
  }
  .compact .value {
    font-size: var(--text-2xs);
  }
</style>
