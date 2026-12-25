<script lang="ts">
  import type { Snippet } from "svelte";
  import { untrack } from "svelte";
  import { BusyBars, Icon } from "../../lib/ui";
  import { t } from "./messages";
  import type { Family, Variant } from "./toolkit";

  /** One tool call, bot call or learning in the thread: a flat line, its detail in a drawer. */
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
    <BusyBars />
  {:else if status === "error"}
    <span class="status icon" role="img" aria-label={t("cartouche_error")} title={t("cartouche_error")}
      ><Icon name="cross" /></span
    >
  {:else if status === "denied"}
    <span class="status">{t("cartouche_denied")}</span>
  {/if}
  {#if children}
    <span class="chev" class:open><Icon name="down" /></span>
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
  .external {
    --tool-color: var(--tool-external);
  }
  .cartouche.quiet {
    --tool-color: var(--tool-other);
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
    min-height: var(--touch-sm);
    padding: 2px 0;
    border: 0;
    background: none;
    color: var(--text-1);
    font: inherit;
    font-size: var(--text-xs);
    text-align: left;
  }
  button.row {
    cursor: pointer;
  }
  @media (pointer: coarse) {
    button.row {
      min-height: var(--touch);
    }
  }
  button.row:focus-visible {
    outline: var(--focus-width) solid var(--accent-focus);
    outline-offset: calc(-1 * var(--focus-width));
    border-radius: var(--radius-xs);
  }

  .lcd {
    position: relative;
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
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
    color: var(--text-1);
    font-weight: 500;
  }
  .danger strong {
    color: var(--danger-text);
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

  .drawer {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: var(--space-2);
    min-width: 0;
    padding: 0 0 var(--space-2) var(--space-5);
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
  :global(:root[data-motion="reduced"]) .spark {
    animation: none;
  }
  :global(:root[data-motion="reduced"]) .spark {
    display: none;
  }
  @media (prefers-reduced-motion: reduce) {
    .live,
    .spark {
      animation: none;
    }
    .spark {
      display: none;
    }
  }
</style>
