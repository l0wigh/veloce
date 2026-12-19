<script lang="ts">
  import type { Snippet } from "svelte";
  import { router } from "../router/router.svelte";

  // A row of a list, in a card: what leads (usually an avatar in its frame),
  // the text, and what is at the end. With `href`, the whole body is a link.
  let {
    href,
    accent = false,
    leading,
    children,
    trailing,
  }: {
    href?: string;
    /** Something waits for the human here: a soft green outline. */
    accent?: boolean;
    leading?: Snippet;
    children: Snippet;
    trailing?: Snippet;
  } = $props();
</script>

<li class:accent>
  {#if href}
    <a {href} onclick={router.follow}>
      {@render leading?.()}
      <span class="text">{@render children()}</span>
    </a>
  {:else}
    <div class="body">
      {@render leading?.()}
      <span class="text">{@render children()}</span>
    </div>
  {/if}
  {@render trailing?.()}
</li>

<style>
  li {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    background: var(--surface-1);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-md);
    padding-right: var(--space-2);
  }
  @media (hover: hover) and (pointer: fine) {
    li:hover {
      border-color: var(--border-strong);
    }
  }
  li.accent {
    border-color: var(--accent-border);
  }
  a,
  .body {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
    min-height: var(--touch);
    padding: var(--space-3) 0 var(--space-3) var(--space-3);
    border-radius: var(--radius-md);
    color: inherit;
    text-decoration: none;
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
</style>
