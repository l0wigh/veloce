<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLAttributes } from "svelte/elements";

  let {
    children,
    class: extra = "",
    ...rest
  }: HTMLAttributes<HTMLDivElement> & { children: Snippet } = $props();
</script>

<div class="card {extra}" {...rest}>{@render children()}</div>

<style>
  .card {
    background: var(--v-glass);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-md);
    padding: var(--v-space-4);
  }
</style>
