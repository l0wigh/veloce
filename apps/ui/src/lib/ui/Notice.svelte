<script lang="ts">
  import type { Snippet } from "svelte";

  // A message in a box: an error, a warning, a piece of information.
  let {
    tone = "info",
    role,
    children,
    action,
  }: {
    tone?: "info" | "ok" | "danger";
    role?: "alert" | "status";
    children: Snippet;
    /** A button next to the text. */
    action?: Snippet;
  } = $props();
</script>

<div class="notice {tone}" {role}>
  <span>{@render children()}</span>
  {@render action?.()}
</div>

<style>
  .notice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
  }
  span {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .info {
    background: var(--info-soft);
    border-color: var(--accent-border);
    color: var(--info);
  }
  .ok {
    background: var(--success-soft);
    border-color: var(--success-border);
    color: var(--success-text);
  }
  .danger {
    background: var(--danger-soft);
    border-color: var(--danger-border);
    color: var(--danger-text);
  }
</style>
