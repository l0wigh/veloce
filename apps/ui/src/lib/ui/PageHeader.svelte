<script lang="ts">
  import type { Snippet } from "svelte";
  import { router } from "../router/router.svelte";
  import Button from "./Button.svelte";
  import Logo from "./Logo.svelte";
  import PixelIcon from "./PixelIcon.svelte";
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
    <Button icon href={back} onclick={router.follow} aria-label={t("back")}><PixelIcon name="back" /></Button>
  {:else if leading}
    {@render leading()}
  {:else}
    <!-- On a phone the root screens carry the logo, as in the mock-up. -->
    <span class="brand"><Logo size={22} /></span>
  {/if}
  {#if subtitle}
    <div class="titles">
      <h1>{title}</h1>
      <span class="sub mono">{subtitle}</span>
    </div>
  {:else}
    <h1>{title}</h1>
  {/if}
  {#if actions}<div class="tools">{@render actions()}</div>{/if}
</header>

<style>
  header {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 10px;
    min-height: 54px;
    padding: calc(6px + env(safe-area-inset-top)) var(--space-4) 6px;
    border-bottom: 1px solid var(--border);
  }
  .brand {
    display: none;
  }
  @media (max-width: 799px) {
    .brand {
      display: flex;
    }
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
    font-size: var(--text-md);
    font-weight: 600;
    letter-spacing: -0.01em;
    line-height: 1.25;
  }
  .tools {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 6px;
  }
</style>
