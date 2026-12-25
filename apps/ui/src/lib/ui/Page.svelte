<script lang="ts">
  import type { Snippet } from "svelte";
  import PageHeader from "./PageHeader.svelte";

  let {
    title,
    subtitle,
    back,
    backOnDesktop,
    leading,
    actions,
    children,
    footer,
  }: {
    title: string;
    subtitle?: string;
    back?: string;
    backOnDesktop?: boolean;
    leading?: Snippet;
    actions?: Snippet;
    children: Snippet;
    /** Stays at the bottom, under the scrolling content. */
    footer?: Snippet;
  } = $props();
</script>

<PageHeader {title} {subtitle} {back} {backOnDesktop} {leading} {actions} />
<div class="scroll">
  <div class="column">{@render children()}</div>
</div>
{#if footer}<div class="footer"><div class="column">{@render footer()}</div></div>{/if}

<style>
  /* The content scrolls below the bar (PageHeader). */
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: var(--page-pad);
    padding-top: var(--island-clear);
    padding-bottom: var(--scroll-end, 28px);
  }
  @media (max-width: 799px) {
    .scroll {
      padding: var(--page-pad-phone);
      padding-top: var(--island-clear);
      padding-bottom: var(--scroll-end, 24px);
    }
  }
  .column {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    width: 100%;
    max-width: var(--column-width);
    margin: 0 auto;
  }
  .footer {
    flex-shrink: 0;
    padding: var(--space-3) var(--space-4) max(var(--space-3), env(safe-area-inset-bottom));
  }
</style>
