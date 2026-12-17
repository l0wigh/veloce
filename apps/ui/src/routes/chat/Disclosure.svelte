<script lang="ts">
  import type { Snippet } from "svelte";
  import { Icon } from "../../lib/ui";

  /** A pill that opens on a timeline: the reasoning and the tool calls of a reply. */
  let {
    open = $bindable(false),
    alert = false,
    summary,
    children,
  }: {
    open?: boolean;
    /** Something went wrong: the pill is outlined in the danger colour. */
    alert?: boolean;
    summary: Snippet;
    children: Snippet;
  } = $props();
</script>

<details bind:open>
  <summary class:alert>
    {@render summary()}
    <span class="chevron"><Icon name="chevron" size={14} /></span>
  </summary>
  <div class="timeline">{@render children()}</div>
</details>

<style>
  details {
    min-width: 0;
  }
  summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: fit-content;
    max-width: 100%;
    min-height: var(--touch-sm);
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    background: var(--surface-1);
    cursor: pointer;
    color: var(--text-2);
    font-size: var(--text-sm);
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary:hover {
    background: var(--surface-2);
  }
  .alert {
    border-color: var(--danger);
  }
  .chevron {
    display: flex;
    flex-shrink: 0;
    transition: transform var(--dur-panel);
  }
  details[open] .chevron {
    transform: rotate(90deg);
  }
  .timeline {
    min-width: 0;
    margin: var(--space-2) 0 0 var(--space-3);
    padding-left: var(--space-3);
    border-left: 1px solid var(--border-strong);
    color: var(--text-2);
  }
  @media (max-width: 799px), (pointer: coarse) {
    summary {
      min-height: var(--touch);
      /* Still round when a summary takes two lines. */
      border-radius: var(--radius-lg);
    }
  }
</style>
