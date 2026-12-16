<script lang="ts">
  import type { Snippet } from "svelte";
  import PageHeader from "./PageHeader.svelte";

  let {
    title,
    back,
    leading,
    actions,
    children,
    footer,
  }: {
    title: string;
    back?: string;
    leading?: Snippet;
    actions?: Snippet;
    children: Snippet;
    /** Stays at the bottom, under the scrolling content. */
    footer?: Snippet;
  } = $props();
</script>

<PageHeader {title} {back} {leading} {actions} />
<div class="scroll">
  <div class="column">{@render children()}</div>
</div>
{#if footer}<div class="footer"><div class="column">{@render footer()}</div></div>{/if}

<style>
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: var(--v-space-4);
    /* Room for the header floating above. */
    padding-top: calc(var(--v-header) + env(safe-area-inset-top) + var(--v-space-2));
    scroll-padding-top: calc(var(--v-header) + env(safe-area-inset-top));
  }
  .column {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-4);
    width: 100%;
    max-width: 780px;
    margin: 0 auto;
  }
  .footer {
    flex-shrink: 0;
    padding: var(--v-space-3) var(--v-space-4) max(var(--v-space-3), env(safe-area-inset-bottom));
  }
</style>
