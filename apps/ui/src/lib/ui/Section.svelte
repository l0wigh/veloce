<script lang="ts">
  import type { Snippet } from "svelte";

  // A titled group of a settings screen.
  let { title, children }: { title: string; children: Snippet } = $props();
</script>

<section>
  <h2>{title}</h2>
  {@render children()}
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  h2 {
    font-size: var(--text-sm);
    font-weight: 650;
    color: var(--text-2);
  }
</style>
