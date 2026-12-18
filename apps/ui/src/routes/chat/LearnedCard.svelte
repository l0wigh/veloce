<script lang="ts">
  import { CopyButton, PixelIcon, ScrollX } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import type { Kind } from "./learned";
  import { t } from "./messages";

  /** A cartridge: what a bot learned, folded, with its detail in a drawer. */
  let {
    kind,
    title,
    detail = "",
    result = "",
    live = false,
  }: { kind: Kind; title: string; detail?: string; result?: string; live?: boolean } = $props();

  let open = $state(false);
  const copyText = $derived([detail, result].filter(Boolean).join("\n"));
  const SPARKS = [0, 1, 2, 3];
</script>

<div class="card {kind}" class:live>
  <button type="button" class="row" aria-expanded={open} onclick={() => (open = !open)}>
    <span class="lcd">
      <PixelIcon name={kind} />
      {#if live}
        {#each SPARKS as n (n)}<i class="spark s{n}" aria-hidden="true"></i>{/each}
      {/if}
    </span>
    <span class="text">
      <strong>{t(`learned_${kind}`)}</strong>
      <span class="sum">{visible(title)}</span>
    </span>
    <span class="badge">{t("learned_saved")}</span>
    <span class="chev" class:open><PixelIcon name="down" /></span>
  </button>
  {#if open}
    <div class="drawer">
      {#if detail}<ScrollX><pre>{visible(detail)}</pre></ScrollX>{/if}
      {#if result}<p class="result">{visible(result)}</p>{/if}
      <CopyButton text={copyText} />
    </div>
  {/if}
</div>

<style>
  .card {
    --tint: var(--learn-memory);
    max-width: 100%;
    min-width: 0;
    overflow: hidden;
    border: 1px solid color-mix(in srgb, var(--tint) 30%, transparent);
    border-bottom-width: 2px;
    border-radius: 12px;
    background: linear-gradient(color-mix(in srgb, var(--tint) 7%, transparent), color-mix(in srgb, var(--tint) 7%, transparent)), var(--island-bg);
  }
  .skill {
    --tint: var(--learn-skill);
  }
  .upgrade {
    --tint: var(--learn-upgrade);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    width: 100%;
    min-height: 44px;
    padding: 8px 10px;
    border: 0;
    background: none;
    color: var(--text-1);
    font: inherit;
    text-align: left;
    cursor: pointer;
    transform: translateY(0);
    transition: transform var(--dur-press) ease-out;
  }
  .row:active {
    transform: translateY(var(--press-depth));
  }
  .lcd {
    position: relative;
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: 1px solid color-mix(in srgb, var(--tint) 35%, transparent);
    border-radius: 8px;
    background: color-mix(in srgb, var(--tint) 14%, transparent);
    color: var(--tint);
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    font-size: var(--text-sm);
  }
  strong {
    color: var(--tint);
    font-weight: 700;
  }
  .sum {
    overflow: hidden;
    color: var(--text-2);
    font-size: var(--text-xs);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .badge {
    flex-shrink: 0;
    padding: 1px 8px;
    border-radius: var(--radius-pill);
    background: color-mix(in srgb, var(--tint) 14%, transparent);
    color: var(--tint);
    font-size: var(--text-xs);
    font-weight: 600;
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
    align-items: flex-start;
    gap: var(--space-2);
    padding: 0 10px 10px;
  }
  .drawer :global(.scroll-x) {
    width: 100%;
  }
  pre {
    margin: 0;
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .result {
    margin: 0;
    color: var(--text-2);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }

  /* One-shot: the card appears, four pixel sparks fly off the mini-screen, calm. */
  .live {
    animation: arrive 0.3s ease-out;
  }
  .spark {
    position: absolute;
    width: 3px;
    height: 3px;
    background: var(--tint);
    opacity: 0;
    animation: spark 0.6s ease-out forwards;
    pointer-events: none;
  }
  .s0 {
    top: -4px;
    left: -4px;
    --dx: -5px;
    --dy: -5px;
  }
  .s1 {
    top: -4px;
    right: -4px;
    --dx: 5px;
    --dy: -5px;
  }
  .s2 {
    bottom: -4px;
    left: -4px;
    --dx: -5px;
    --dy: 5px;
    width: 2px;
    height: 2px;
  }
  .s3 {
    right: -4px;
    bottom: -4px;
    --dx: 5px;
    --dy: 5px;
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
  @media (prefers-reduced-motion: reduce) {
    .live,
    .spark {
      animation: none;
    }
  }
</style>
