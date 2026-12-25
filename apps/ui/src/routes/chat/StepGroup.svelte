<script lang="ts">
  import type { Snippet } from "svelte";
  import { BusyBars, Icon } from "../../lib/ui";
  import { t } from "./messages";

  /**
   * The intermediate steps of a turn under one line. `current`: what is being
   * done, while the group is the one at work. No duration: the steps of a turn
   * are not timed.
   */
  let { count, current, children }: { count: number; current?: string; children: Snippet } = $props();

  let open = $state(false);
  const actions = $derived(t(count === 1 ? "actions_one" : "actions_other", { n: count }));
</script>

<div class="steps" aria-busy={current ? "true" : undefined}>
  <button type="button" class="summary" aria-expanded={open} onclick={() => (open = !open)}>
    <span class="chev" class:open><Icon name="chevron" size={12} /></span>
    {#if current}
      <BusyBars />
      <span class="current">{current}</span>
    {/if}
    <span class="count">{actions}</span>
  </button>
  <!-- Built only when opened: results can be large. -->
  {#if open}
    <div class="list">{@render children()}</div>
  {/if}
</div>

<style>
  .steps {
    min-width: 0;
  }
  .summary {
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    min-height: var(--touch-sm);
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-2);
    font-size: var(--text-xs);
    cursor: pointer;
  }
  .summary:hover {
    color: var(--text-1);
  }
  @media (pointer: coarse) {
    .summary {
      min-height: var(--touch);
    }
  }
  .chev {
    display: flex;
    flex-shrink: 0;
  }
  .chev.open {
    transform: rotate(90deg);
  }
  .current {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-1);
  }
  .count {
    flex-shrink: 0;
    font-variant-numeric: tabular-nums;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    margin-top: 4px;
    padding-left: var(--space-3);
    border-left: 2px solid var(--border);
  }
</style>
