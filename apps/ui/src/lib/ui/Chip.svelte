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
    gap: var(--v-space-2);
    min-height: 24px;
    padding: 0 var(--v-space-3);
    border: 1px solid transparent;
    border-radius: var(--v-radius-pill);
    background: var(--v-glass);
    font-size: var(--v-text-xs);
    font-weight: 550;
    white-space: nowrap;
  }
  button {
    min-height: 30px;
    cursor: pointer;
    border-color: var(--v-border);
  }
  .accent,
  .selected {
    background: var(--v-accent-soft);
    color: var(--v-accent);
  }
  .ok {
    background: var(--v-ok-soft);
    color: var(--v-ok);
  }
  .danger {
    background: var(--v-danger-soft);
    color: var(--v-danger);
  }
  .info {
    background: var(--v-info-soft);
    color: var(--v-info);
  }
</style>
