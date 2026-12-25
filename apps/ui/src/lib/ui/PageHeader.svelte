<script lang="ts">
  import type { Snippet } from "svelte";
  import { router } from "../router/router.svelte";
  import QuotasHud from "../shell/QuotasHud.svelte";
  import { t as shell } from "../shell/messages";
  import { session, ui } from "../stores";
  import Button from "./Button.svelte";
  import Icon from "./Icon.svelte";
  import { t } from "./messages";

  let {
    title,
    subtitle,
    back,
    backOnDesktop = true,
    leading,
    actions,
    onInfo,
    infoOpen = false,
    id,
    element = $bindable(),
  }: {
    title: string;
    /** A second line, small: where the screen is. */
    subtitle?: string;
    /** Path of the parent screen. */
    back?: string;
    /** false: the back key only exists on a phone (< 800px). */
    backOnDesktop?: boolean;
    /** Shown in a frame of var(--island-lead): 24px. */
    leading?: Snippet;
    actions?: Snippet;
    /** Makes the leading and the titles one button (an info card, for instance). */
    onInfo?: () => void;
    /** aria-expanded of that button. */
    infoOpen?: boolean;
    id?: string;
    /** The bar itself, to place a card right under it. */
    element?: HTMLElement;
  } = $props();

  // Nothing during the very first connection: only once the server has answered once.
  const offline = $derived(session.info !== null && session.status !== "open");
</script>

{#snippet head()}
  {#if leading}
    <span class="lead">{@render leading()}</span>
  {/if}
  <span class="titles">
    <h1>{title}</h1>
    {#if subtitle}<span class="sub">{subtitle}</span>{/if}
  </span>
{/snippet}

{#snippet menu()}
  <span class="menu">
    <Button icon aria-label={shell("menu_open")} title={shell("menu_open")} aria-haspopup="dialog" onclick={() => (ui.drawerOpen = true)}>
      <Icon name="menu" />
    </Button>
  </span>
{/snippet}

<div class="slot">
  <header class="island" bind:this={element} {id} data-island>
    {#if back}
      <span class="back" class:phone={!backOnDesktop}>
        <Button icon href={back} onclick={router.follow} aria-label={t("back")}>
          <Icon name="back" />
        </Button>
      </span>
    {/if}
    {#if !back}{@render menu()}{/if}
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
    <!-- On a phone only: a wide screen has it in the sidebar. -->
    <QuotasHud place="mobile" />
  </header>
</div>

<style>
  /* A flat bar at the top of the panel; the content scrolls below it, never under it. */
  .slot {
    position: relative;
    z-index: var(--z-island);
    flex: none;
  }
  .island {
    --island-lead: 24px;
    display: flex;
    align-items: center;
    gap: 10px;
    height: var(--island-height);
    padding: env(safe-area-inset-top, 0px) calc(12px + env(safe-area-inset-right, 0px)) 0 calc(12px + env(safe-area-inset-left, 0px));
    border-bottom: var(--hairline) solid var(--border);
    background: var(--canvas);
  }
  .menu,
  .back {
    display: flex;
    flex: none;
  }
  @media (min-width: 800px) {
    .island {
      padding: 0 16px;
    }
    .back.phone,
    .menu {
      display: none;
    }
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
    border-radius: var(--radius-sm);
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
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
    color: var(--danger-text);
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
