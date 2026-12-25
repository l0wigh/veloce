<script lang="ts">
  import type { Snippet } from "svelte";
  import { Icon } from "../../lib/ui";

  // A titled block of a form, that folds.
  let {
    title,
    open = $bindable(false),
    bad = "",
    children,
  }: {
    title: string;
    open?: boolean;
    /** Said next to the title when something inside is wrong. */
    bad?: string;
    children: Snippet;
  } = $props();
</script>

<details bind:open>
  <summary>
    <span class="chevron"><Icon name="chevron" size={14} /></span>
    <span class="title">{title}</span>
    {#if bad}<span class="bad">{bad}</span>{/if}
  </summary>
  <div class="stack inner">{@render children()}</div>
</details>

<style>
  details {
    min-width: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }
  summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--touch-target);
    padding: 0 var(--space-3);
    border-radius: var(--radius-md);
    font-size: var(--text-sm);
    font-weight: 600;
    list-style: none;
    cursor: pointer;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  .chevron {
    display: inline-flex;
    color: var(--text-2);
    transition: transform var(--dur-fast) ease;
  }
  details[open] .chevron {
    transform: rotate(90deg);
  }
  .title {
    min-width: 0;
  }
  .bad {
    margin-left: auto;
    color: var(--danger-text);
    font-size: var(--text-xs);
    font-weight: 500;
  }
  .inner {
    padding: var(--space-1) var(--space-3) var(--space-3);
  }
</style>
