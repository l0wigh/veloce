<script lang="ts">
  import type { Snippet } from "svelte";

  let { title, message, children }: { title: string; message?: string; children?: Snippet } =
    $props();
</script>

<div class="empty">
  <h2>{title}</h2>
  {#if message}<p>{message}</p>{/if}
  {@render children?.()}
</div>

<style>
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-6) var(--space-4);
    text-align: center;
  }
  p {
    color: var(--text-2);
  }
</style>
