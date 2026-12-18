<script lang="ts">
  import type { Snippet } from "svelte";
  import { router } from "../router/router.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "./messages";

  let {
    title,
    subtitle,
    back,
    leading,
    actions,
  }: {
    title: string;
    /** A second line, small and monospaced: where the screen is. */
    subtitle?: string;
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
  {#if subtitle}
    <div class="titles">
      <h1>{title}</h1>
      <span class="sub mono">{subtitle}</span>
    </div>
  {:else}
    <h1>{title}</h1>
  {/if}
  {@render actions?.()}
</header>

<style>
  header {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: var(--space-2);
    min-height: 54px;
    padding: env(safe-area-inset-top) var(--space-4) 0;
    border-bottom: 1px solid var(--border);
  }
  a {
    display: grid;
    place-items: center;
    width: var(--touch);
    height: var(--touch);
    margin-left: calc(-1 * var(--space-3));
    color: var(--text-2);
  }
  .titles {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .titles h1 {
    flex: none;
    font-size: var(--text-md);
    font-weight: 600;
    line-height: 1.25;
  }
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-3);
    font-size: var(--text-xs);
  }
  h1 {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--text-lg);
  }
</style>
