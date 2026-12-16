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
    gap: var(--v-space-2);
    width: fit-content;
    max-width: 100%;
    min-height: 32px;
    padding: 0 var(--v-space-3);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-pill);
    background: var(--v-surface);
    cursor: pointer;
    color: var(--v-muted);
    font-size: var(--v-text-sm);
    list-style: none;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  .alert {
    border-color: var(--v-danger);
  }
  .chevron {
    display: flex;
    flex-shrink: 0;
    transition: transform 200ms;
  }
  details[open] .chevron {
    transform: rotate(90deg);
  }
  .timeline {
    min-width: 0;
    margin: var(--v-space-2) 0 0 var(--v-space-3);
    padding-left: var(--v-space-3);
    border-left: 1px solid var(--v-border-strong);
    color: var(--v-muted);
  }
  @media (max-width: 799px), (pointer: coarse) {
    summary {
      min-height: var(--v-touch);
      /* Still round when a summary takes two lines. */
      border-radius: var(--v-radius-lg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .chevron {
      transition: none;
    }
  }
</style>
