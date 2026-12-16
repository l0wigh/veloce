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
    <a href={back} onclick={router.follow} aria-label={t("back")}><Icon name="back" /></a>
  {/if}
  {@render leading?.()}
  <h1>{title}</h1>
  {@render actions?.()}
</header>

<style>
  header {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: var(--v-space-2);
    min-height: 54px;
    padding: env(safe-area-inset-top) var(--v-space-4) 0;
    border-bottom: 1px solid var(--v-border);
  }
  a {
    display: grid;
    place-items: center;
    width: var(--v-touch);
    height: var(--v-touch);
    margin-left: calc(-1 * var(--v-space-3));
    color: var(--v-muted);
  }
  h1 {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--v-text-lg);
  }
</style>
