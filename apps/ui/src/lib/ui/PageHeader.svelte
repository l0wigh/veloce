<script lang="ts">
  import type { Snippet } from "svelte";
  import { router } from "../router/router.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "./messages";

  let {
    title,
    back,
    leading,
    actions,
  }: {
    title: string;
    /** Path of the parent screen. */
    back?: string;
    leading?: Snippet;
    actions?: Snippet;
  } = $props();
</script>

<header>
  {#if back}
    <a class="back liquid-glass" href={back} onclick={router.follow} aria-label={t("back")}>
      <Icon name="back" size={16} />
    </a>
  {/if}
  <div class="name liquid-glass" class:led={leading}>
    {@render leading?.()}
    <h1>{title}</h1>
  </div>
  {#if actions}
    <div class="actions liquid-glass">{@render actions()}</div>
  {/if}
</header>

<style>
  /* Floats over the scrolling content below, which leaves it room with its own padding. */
  header {
    position: relative;
    z-index: 1;
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: var(--v-space-2);
    height: calc(var(--v-header) + env(safe-area-inset-top));
    margin-bottom: calc(-1 * (var(--v-header) + env(safe-area-inset-top)));
    padding: env(safe-area-inset-top) var(--v-space-4) 0;
    /* Between the pills, the page stays reachable. */
    pointer-events: none;
  }
  header > * {
    pointer-events: auto;
  }
  .back {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: var(--v-touch);
    height: var(--v-touch);
    border-radius: var(--v-radius-pill);
    color: var(--v-ink);
  }
  .back :global(svg) {
    opacity: 0.8;
  }
  .name {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
    min-width: 0;
    height: var(--v-touch);
    padding: 0 var(--v-space-4);
    border-radius: var(--v-radius-pill);
  }
  .name.led {
    padding-left: var(--v-space-2);
  }
  h1 {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--v-text-lg);
  }
  .actions {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: var(--v-space-2);
    margin-left: auto;
    padding: var(--v-space-1);
    border-radius: var(--v-radius-pill);
  }
  /* A screen may pass actions that show nothing for now. */
  .actions:empty {
    display: none;
  }
</style>
