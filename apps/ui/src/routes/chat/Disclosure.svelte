<script lang="ts">
  import type { Snippet } from "svelte";
  import { Icon } from "../../lib/ui";

  /**
   * The mock-up's `.disc-box`: a 36px line (what, then what it came to, then a
   * chevron) that opens on a recessed body. The reasoning and the tool calls.
   */
  let {
    open = $bindable(false),
    alert = false,
    rail = false,
    plain = false,
    summary,
    aside,
    children,
  }: {
    open?: boolean;
    /** Something went wrong: the box is outlined in the danger colour. */
    alert?: boolean;
    /** The body is a timeline: its steps hang on a thin rail. */
    rail?: boolean;
    /** The body has its own padding and the colour of the box (tool calls). */
    plain?: boolean;
    summary: Snippet;
    /** What is said on the right of the line, before the chevron. */
    aside?: Snippet;
    children: Snippet;
  } = $props();
</script>

<details class="box" class:alert bind:open>
  <summary>
    <span class="left">{@render summary()}</span>
    <span class="right">
      {@render aside?.()}
      <span class="chevron"><Icon name="chevron" size={12} /></span>
    </span>
  </summary>
  <div class="body" class:rail class:plain>
    {#if rail}<div class="tl-rail">{@render children()}</div>{:else}{@render children()}{/if}
  </div>
</details>

<style>
  .box {
    width: 100%;
    min-width: 0;
    max-width: 100%;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-box);
    background: var(--card);
  }
  .alert {
    border-color: var(--danger);
  }
  summary {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    min-height: var(--disc-height);
    padding: 6px 10px;
    color: var(--text-2);
    font-size: var(--text-xs);
    list-style: none;
    cursor: pointer;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  @media (hover: hover) and (pointer: fine) {
    summary:hover {
      background: var(--card-hover);
      color: var(--text-1);
    }
  }
  .left {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }
  .right {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 6px;
    color: var(--text-3);
    font-size: var(--text-2xs);
  }
  .chevron {
    display: flex;
    transition: transform var(--dur-panel);
  }
  .box[open] > summary .chevron {
    transform: rotate(90deg);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
    padding: 10px var(--space-3);
    border-top: 1px solid var(--line);
    background: var(--recessed);
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .plain {
    gap: 0;
    padding: 0;
    background: var(--card);
  }
  .tl-rail {
    display: flex;
    flex-direction: column;
    gap: 9px;
    min-width: 0;
    padding-left: 11px;
    border-left: 1.5px solid var(--line-strong);
  }
  @media (pointer: coarse) {
    summary {
      min-height: var(--touch);
    }
  }
</style>
