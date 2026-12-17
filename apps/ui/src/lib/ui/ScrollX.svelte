<script lang="ts">
  import type { Snippet } from "svelte";

  // What is wider than the column (a diff, a log, a table) scrolls on its own.
  let { children }: { children: Snippet } = $props();
</script>

<div class="scroll-x">{@render children()}</div>

<style>
  .scroll-x {
    display: block;
    width: 100%;
    max-width: 100%;
    min-width: 0;
    overflow-x: auto;
    -webkit-overflow-scrolling: touch;
    border-radius: var(--radius-sm);
  }
</style>
