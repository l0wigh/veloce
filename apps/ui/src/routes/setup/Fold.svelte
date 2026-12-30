<script lang="ts">
  // A line that opens on more: other providers, advanced options, a log.
  import type { Snippet } from "svelte";
  import { Icon } from "../../lib/ui";

  let {
    title,
    open = $bindable(false),
    children,
  }: { title: string; open?: boolean; children: Snippet } = $props();
</script>

<div class="fold">
  <button type="button" aria-expanded={open} onclick={() => (open = !open)}>
    <span>{title}</span>
    <span class="mark" class:open><Icon name="chevron" /></span>
  </button>
  {#if open}<div class="inside">{@render children()}</div>{/if}
</div>

<style>
  .fold {
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    width: 100%;
    min-height: var(--touch);
    padding: var(--space-2) 14px;
    border: 0;
    border-radius: inherit;
    background: none;
    font-weight: 500;
    text-align: left;
    cursor: pointer;
  }
  .mark {
    display: inline-flex;
    color: var(--text-2);
    transform: rotate(90deg);
    transition: transform var(--dur-fast) ease;
  }
  .mark.open {
    transform: rotate(-90deg);
  }
  .inside {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-1) 14px 14px;
  }
</style>
