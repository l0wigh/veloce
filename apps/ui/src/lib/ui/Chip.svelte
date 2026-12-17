<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    tone = "neutral",
    selected,
    onclick,
    children,
  }: {
    tone?: "neutral" | "accent" | "ok" | "danger" | "info";
    /** For a chip used as a filter. */
    selected?: boolean;
    onclick?: () => void;
    children: Snippet;
  } = $props();
</script>

{#if onclick}
  <button type="button" class="chip {tone}" class:selected aria-pressed={selected} {onclick}>
    {@render children()}
  </button>
{:else}
  <span class="chip {tone}">{@render children()}</span>
{/if}

<style>
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 24px;
    padding: 0 var(--space-3);
    border: 1px solid transparent;
    border-radius: var(--radius-pill);
    background: var(--surface-3);
    font-size: var(--text-xs);
    font-weight: 550;
    white-space: nowrap;
  }
  button {
    min-height: 30px;
    cursor: pointer;
    border-color: var(--border);
  }
  .accent,
  .selected {
    background: var(--accent-soft);
    color: var(--accent);
  }
  .ok {
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .danger {
    background: var(--danger-soft);
    color: var(--danger);
  }
  .info {
    background: var(--info-soft);
    color: var(--info);
  }
</style>
