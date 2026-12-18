<script lang="ts">
  import type { Snippet } from "svelte";
  import { router } from "../router/router.svelte";
  import { session } from "../stores";
  import Button from "./Button.svelte";
  import Logo from "./Logo.svelte";
  import PixelIcon from "./PixelIcon.svelte";
  import { t } from "./messages";

  let {
    title,
    subtitle,
    back,
    backOnDesktop = true,
    leading,
    actions,
    compact = false,
    onInfo,
    infoOpen = false,
    id,
    element = $bindable(),
  }: {
    title: string;
    /** A second line, small: where the screen is. Hidden when compact. */
    subtitle?: string;
    /** Path of the parent screen. */
    back?: string;
    /** false: the back key only exists on a phone (< 800px). */
    backOnDesktop?: boolean;
    /** Shown in a frame of var(--island-lead): 24px, 20px when compact. */
    leading?: Snippet;
    actions?: Snippet;
    /** Scrolled: a lower island, the title on one line, no subtitle. */
    compact?: boolean;
    /** Makes the leading and the titles one button (an info card, for instance). */
    onInfo?: () => void;
    /** aria-expanded of that button. */
    infoOpen?: boolean;
    id?: string;
    /** The island itself, to place a card right under it. */
    element?: HTMLElement;
  } = $props();

  // Nothing during the very first connection: only once the server has answered once.
  const offline = $derived(session.info !== null && session.status !== "open");
</script>

{#snippet head()}
  {#if leading}
    <span class="lead">{@render leading()}</span>
  {:else if !back}
    <!-- On a phone the root screens carry the logo; on a desktop the sidebar has it. -->
    <span class="brand"><Logo size={20} /></span>
  {/if}
  <span class="titles">
    <h1>{title}</h1>
    {#if subtitle}<span class="sub">{subtitle}</span>{/if}
  </span>
{/snippet}

<div class="slot">
  <div class="fade" aria-hidden="true"></div>
  <header class="island" class:compact bind:this={element} {id} data-island>
    {#if back}
      <span class="back" class:phone={!backOnDesktop}>
        <Button icon class="island-back" href={back} onclick={router.follow} aria-label={t("back")}>
          <PixelIcon name="back" />
        </Button>
      </span>
    {/if}
    {#if onInfo}
      <button type="button" class="head info" aria-expanded={infoOpen} onclick={onInfo}>{@render head()}</button>
    {:else}
      <div class="head">{@render head()}</div>
    {/if}
    {#if offline}
      <span class="offline" role="status">
        <span class="pill"><i aria-hidden="true"></i>{t("offline")}</span>
        <Button small onclick={() => session.reconnect()} aria-label={t("reconnect_label")}>{t("reconnect")}</Button>
      </span>
    {/if}
    {#if actions}<div class="tools">{@render actions()}</div>{/if}
  </header>
</div>

<style>
  /* A zero-height slot at the top of the panel: the fade and the island float over
     the content, which scrolls under them (its padding-top is var(--island-clear)). */
  .slot {
    position: relative;
    z-index: var(--z-island);
    flex: none;
    height: 0;
  }
  .fade {
    position: absolute;
    top: 0;
    right: 0;
    left: 0;
    height: calc(var(--island-top) + var(--island-height) + 14px);
    background: var(--fade-top);
    pointer-events: none;
  }
  .island {
    --island-lead: 24px;
    position: absolute;
    top: var(--island-top);
    left: calc(var(--island-side) + env(safe-area-inset-left, 0px));
    right: calc(var(--island-side) + env(safe-area-inset-right, 0px));
    display: flex;
    align-items: center;
    gap: 10px;
    height: var(--island-height);
    padding: 6px 8px;
    border: 1px solid var(--island-border);
    border-radius: var(--island-radius);
    background: var(--island-bg);
    box-shadow: var(--island-shadow);
    transition:
      height var(--dur-panel) ease,
      padding var(--dur-panel) ease;
  }
  .island.compact {
    --island-lead: 20px;
    height: var(--island-height-compact);
    padding-block: 4px;
  }
  @media (min-width: 800px) {
    .island {
      right: 0;
      left: 0;
      width: min(var(--column-width), 100% - 2 * var(--island-gutter));
      margin: 0 auto;
      padding: 6px 10px;
    }
    .island.compact {
      padding-block: 3px;
    }
    .back.phone,
    .brand {
      display: none;
    }
  }

  .back {
    display: flex;
    flex: none;
  }
  /* The back key: 36px, the 40px tap area and the PBT bevel come from Button. */
  .back :global(.island-back) {
    width: 36px;
    height: 36px;
    min-height: 36px;
    border-radius: 10px;
  }
  .compact .back :global(.island-back) {
    width: 32px;
    height: 32px;
    min-height: 32px;
  }

  .head {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  button.info {
    min-height: var(--touch-target);
    margin: -2px 0;
    padding: 0 4px;
    border: 0;
    border-radius: 10px;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
    transition: background-color var(--dur-fast) ease;
  }
  /* Only with a real pointer: on a phone, :hover sticks after a tap and paints a
     second background inside the island. */
  @media (hover: hover) {
    button.info:hover {
      background: var(--surface-2);
    }
  }
  button.info:focus-visible {
    outline: var(--focus-width) solid var(--accent-focus);
    outline-offset: 0;
  }
  .lead {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: center;
    min-width: var(--island-lead);
    height: var(--island-lead);
  }
  .brand {
    display: flex;
    flex: none;
    padding-left: 4px;
  }
  .titles {
    display: flex;
    flex: 1;
    flex-direction: column;
    justify-content: center;
    min-width: 0;
  }
  h1 {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--text-md);
    font-weight: 600;
    letter-spacing: -0.01em;
    line-height: 1.25;
  }
  .sub {
    max-height: 1.3em;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: var(--text-2);
    font-size: var(--text-xs);
    line-height: 1.3;
    transition:
      opacity var(--dur-panel) ease,
      max-height var(--dur-panel) ease;
  }
  .compact .sub {
    max-height: 0;
    opacity: 0;
  }

  .offline {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 9px;
    border-radius: var(--radius-pill);
    background: var(--danger-soft);
    color: var(--danger);
    font-size: var(--text-xs);
    font-weight: 600;
    white-space: nowrap;
  }
  .pill i {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: currentColor;
  }
  .tools {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 6px;
  }
</style>
