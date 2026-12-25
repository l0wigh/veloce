<script lang="ts">
  import type { Snippet } from "svelte";

  /** The state of a row. Amber (`warn`) is only for a permission that waits; violet for a plan. */
  let {
    tone = "neutral",
    children,
  }: {
    tone?: "neutral" | "work" | "warn" | "ok" | "plan" | "danger";
    children: Snippet;
  } = $props();
</script>

<span class="tag {tone}">{@render children()}</span>

<style>
  .tag {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    padding: 1px 6px;
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-xs);
    background: var(--surface);
    color: var(--text-2);
    font-size: var(--text-2xs);
    font-weight: 500;
    line-height: 1.45;
    white-space: nowrap;
  }
  .work {
    border-color: var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .warn {
    border-color: var(--warn-border);
    background: var(--accent-warn-soft);
    color: var(--warn-text);
  }
  .ok {
    border-color: var(--success-border);
    background: var(--success-soft);
    color: var(--success-text);
  }
  .plan {
    border-color: var(--plan-border);
    background: var(--plan-soft);
    color: var(--plan-text);
  }
  .danger {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
</style>
