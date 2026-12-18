<script lang="ts">
  import type { Snippet } from "svelte";
  import { compaction } from "./compact";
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

  let compact = $state(false);
</script>

<PageHeader {title} {subtitle} {back} {backOnDesktop} {leading} {actions} {compact} />
<div class="scroll" onscroll={(e) => (compact = compaction(compact, e.currentTarget.scrollTop))}>
  <div class="column">{@render children()}</div>
</div>
{#if footer}<div class="footer"><div class="column">{@render footer()}</div></div>{/if}

<style>
  /* The content starts under the floating island (PageHeader) and scrolls beneath it. */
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
