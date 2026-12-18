<script lang="ts">
  import type { Snippet } from "svelte";
  import { untrack } from "svelte";
  import { PixelIcon } from "../../lib/ui";
  import { t } from "./messages";
  import type { Family, Variant } from "./toolkit";

  /** A Pixel cartridge: one tool call, bot call or learning in the thread, folded, its detail in a drawer. */
  let {
    family,
    variant = "normal",
    label,
    summary = "",
    state: status = "done",
    celebrate = false,
    open = $bindable(false),
    lcd,
    aside,
    children,
  }: {
    family: Family;
    variant?: Variant;
    label: string;
    summary?: string;
    state?: "idle" | "running" | "done" | "error" | "denied";
    celebrate?: boolean;
    open?: boolean;
    lcd: Snippet;
    aside?: Snippet;
    children?: Snippet;
  } = $props();

  const SPARKS = [0, 1, 2, 3];
  const danger = $derived(variant === "danger" || status === "error" || status === "denied");

  // Celebrated once for the life of the component, never in a loop.
  let played = $state(false);
  let live = $state(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  $effect(() => {
    if (celebrate && !untrack(() => played)) {
      played = true;
      live = true;
      timer = setTimeout(() => (live = false), 600);
    }
  });
  $effect(() => () => clearTimeout(timer));
</script>

{#snippet line()}
  <span class="lcd">
    {@render lcd()}
    {#if live}
      {#each SPARKS as n (n)}<i class="spark s{n}" aria-hidden="true"></i>{/each}
    {/if}
  </span>
  <span class="text">
    <strong>{label}</strong>{#if summary}<span class="sep" aria-hidden="true"> · </span><span class="sum">{summary}</span>{/if}
  </span>
  {@render aside?.()}
  {#if status === "running"}
    <span class="busy" aria-hidden="true"><i></i><i></i><i></i></span>
  {:else if status === "error"}
    <span class="status icon" role="img" aria-label={t("cartouche_error")} title={t("cartouche_error")}
      ><PixelIcon name="cross" /></span
    >
  {:else if status === "denied"}
    <span class="status">{t("cartouche_denied")}</span>
  {/if}
  {#if children}
    <span class="chev" class:open><PixelIcon name="down" /></span>
  {/if}
{/snippet}

<div
  class="cartouche {family}"
  class:danger
  class:quiet={variant === "quiet" && !danger}
  class:live
  aria-busy={status === "running" ? "true" : undefined}
>
  {#if children}
    <button type="button" class="row" aria-expanded={open} onclick={() => (open = !open)}>
      {@render line()}
    </button>
  {:else}
    <div class="row">
      {@render line()}
    </div>
  {/if}
  {#if open && children}
    <div class="drawer">
      {@render children()}
    </div>
  {/if}
</div>

<style>
  .cartouche {
    --tool-color: var(--tool-other);
    max-width: 100%;
    min-width: 0;
    overflow: hidden;
    border: 1px solid color-mix(in srgb, var(--tool-color) 20%, transparent);
    border-bottom-width: 2px;
    border-radius: 12px;
    background:
      linear-gradient(
        color-mix(in srgb, var(--tool-color) 7%, transparent),
        color-mix(in srgb, var(--tool-color) 7%, transparent)
      ),
      var(--island-bg);
  }
  .files {
    --tool-color: var(--tool-files);
  }
  .exec {
    --tool-color: var(--tool-exec);
  }
  .web {
    --tool-color: var(--tool-web);
  }
  .memory {
    --tool-color: var(--tool-memory);
  }
  .skill {
    --tool-color: var(--tool-skill);
  }
  .collab {
    --tool-color: var(--tool-collab);
  }
  .bots {
    --tool-color: var(--tool-bots);
  }
  .other {
    --tool-color: var(--tool-other);
  }
  .cartouche.quiet {
    --tool-color: var(--tool-other);
    opacity: 0.75;
  }
  .cartouche.danger {
    --tool-color: var(--danger);
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    min-width: 0;
    min-height: 40px;
    padding: 7px 10px;
    border: 0;
    background: none;
    color: var(--text-1);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
  }
  button.row {
    cursor: pointer;
    transform: translateY(0);
    transition: transform var(--dur-press) ease-out;
  }
  button.row:active {
    transform: translateY(var(--press-depth));
  }
  button.row:focus-visible {
    outline: var(--focus-width) solid var(--accent-focus);
    outline-offset: calc(-1 * var(--focus-width));
    border-radius: 11px;
  }

  .lcd {
    position: relative;
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: 1px solid color-mix(in srgb, var(--tool-color) 30%, transparent);
    border-radius: 8px;
    background: color-mix(in srgb, var(--tool-color) 15%, transparent);
    color: var(--tool-color);
  }
  .text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  strong {
    color: var(--tool-color);
    font-weight: 600;
  }
  .sep {
    color: var(--text-2);
    opacity: 0.6;
  }
  .sum {
    color: var(--text-2);
  }
  .status {
    flex-shrink: 0;
    color: var(--danger);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .status.icon {
    display: flex;
  }
  .chev {
    display: flex;
    flex-shrink: 0;
    color: var(--text-2);
    transition: transform var(--dur-fast) ease;
  }
  .chev.open {
    transform: rotate(180deg);
  }

  /* Running: three square pixel bars, breathing calmly. */
  .busy {
    display: inline-flex;
    flex-shrink: 0;
    align-items: flex-end;
    gap: 2px;
    height: 10px;
  }
  .busy i {
    width: 3px;
    height: 3px;
    background: var(--tool-color);
    animation: busy 1.2s ease-in-out infinite;
  }
  .busy i:nth-child(2) {
    animation-delay: 0.2s;
  }
  .busy i:nth-child(3) {
    animation-delay: 0.4s;
  }
  @keyframes busy {
    0%,
    100% {
      height: 3px;
      opacity: 0.5;
    }
    50% {
      height: 9px;
      opacity: 1;
    }
  }

  .drawer {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: var(--space-2);
    min-width: 0;
    padding: 0 10px 10px;
  }
  .drawer :global(.scroll-x) {
    width: 100%;
  }

  /* One-shot: the cartridge arrives, four pixel sparks fly off the mini-screen. */
  .live {
    animation: arrive 0.6s ease-out;
  }
  .spark {
    position: absolute;
    width: 3px;
    height: 3px;
    background: var(--tool-color);
    opacity: 0;
    animation: spark 0.6s ease-out forwards;
    pointer-events: none;
  }
  .s0 {
    top: -3px;
    left: -3px;
    --dx: -4px;
    --dy: -4px;
  }
  .s1 {
    top: -3px;
    right: -3px;
    --dx: 4px;
    --dy: -4px;
  }
  .s2 {
    bottom: -3px;
    left: -3px;
    --dx: -4px;
    --dy: 4px;
    width: 2px;
    height: 2px;
  }
  .s3 {
    right: -3px;
    bottom: -3px;
    --dx: 4px;
    --dy: 4px;
    width: 2px;
    height: 2px;
  }
  @keyframes arrive {
    from {
      opacity: 0;
      transform: translateY(4px);
    }
  }
  @keyframes spark {
    0% {
      opacity: 1;
      transform: translate(0, 0);
    }
    100% {
      opacity: 0;
      transform: translate(var(--dx), var(--dy));
    }
  }

  :global(:root[data-motion="reduced"]) .live,
  :global(:root[data-motion="reduced"]) .spark,
  :global(:root[data-motion="reduced"]) .busy i {
    animation: none;
  }
  :global(:root[data-motion="reduced"]) .spark {
    display: none;
  }
  @media (prefers-reduced-motion: reduce) {
    .live,
    .spark,
    .busy i {
      animation: none;
    }
    .spark {
      display: none;
    }
  }
</style>
