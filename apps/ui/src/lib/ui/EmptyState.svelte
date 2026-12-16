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
    gap: var(--v-space-3);
    padding: var(--v-space-6) var(--v-space-4);
    text-align: center;
  }
  p {
    color: var(--v-muted);
  }
</style>
