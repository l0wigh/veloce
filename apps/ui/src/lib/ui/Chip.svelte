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
  button.chip {
    position: relative;
    min-height: var(--touch-sm);
    cursor: pointer;
    border-color: var(--border);
  }
  /* Invisible: the tap area reaches 40px without making the chip bigger. */
  button::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 0;
    right: 0;
    height: var(--touch-target);
    transform: translateY(-50%);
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
