<script lang="ts">
  import type { Snippet } from "svelte";

  let {
    tone = "neutral",
    selected,
    onclick,
    children,
  }: {
    tone?: "neutral" | "accent" | "ok" | "danger" | "info" | "warn" | "plan";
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
    padding: 0 7px;
    border: 1px solid var(--border);
    border-radius: var(--radius-xs);
    background: var(--surface);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 500;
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
    border-color: var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .ok {
    border-color: var(--success-border);
    background: var(--success-soft);
    color: var(--success-text);
  }
  .danger {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  /* Amber: only for permission requests. */
  .warn {
    border-color: var(--warn-border);
    background: var(--accent-warn-soft);
    color: var(--warn-text);
  }
  .plan {
    border-color: var(--plan-border);
    background: var(--plan-soft);
    color: var(--plan-text);
  }
  .info {
    background: var(--info-soft);
    color: var(--info);
  }
</style>
