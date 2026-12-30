<script lang="ts">
  // One choice among several: a provider, a personality, a level of autonomy.
  import type { Snippet } from "svelte";

  let {
    title,
    text,
    selected = false,
    danger = false,
    disabled = false,
    /** With it, the card is a radio button: put the cards in a `role="radiogroup"` with `arrows`. */
    radio = false,
    /** The radio reached by Tab: the selected one, or the first if none is. */
    tabbable = selected,
    /** The card opens something below: whether it is open. */
    expanded,
    onclick,
    leading,
    meta,
  }: {
    title: string;
    text?: string;
    selected?: boolean;
    danger?: boolean;
    disabled?: boolean;
    radio?: boolean;
    tabbable?: boolean;
    expanded?: boolean;
    onclick: () => void;
    leading?: Snippet;
    /** Small marks under the text. */
    meta?: Snippet;
  } = $props();
</script>

<button
  type="button"
  class:selected
  class:danger
  {disabled}
  role={radio ? "radio" : undefined}
  aria-checked={radio ? selected : undefined}
  aria-pressed={radio || expanded !== undefined ? undefined : selected}
  aria-expanded={expanded}
  tabindex={radio && !tabbable ? -1 : undefined}
  {onclick}
>
  {@render leading?.()}
  <span class="main">
    <span class="title">{title}</span>
    {#if text}<span class="text">{text}</span>{/if}
    {#if meta}<span class="meta">{@render meta()}</span>{/if}
  </span>
  {#if radio}<i aria-hidden="true"></i>{/if}
</button>

<style>
  button {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    width: 100%;
    min-height: 76px;
    padding: 13px 14px;
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    text-align: left;
    cursor: pointer;
    transition:
      background-color var(--dur-fast) ease,
      border-color var(--dur-fast) ease;
  }
  @media (hover: hover) and (pointer: fine) {
    button:hover:not(:disabled, .selected) {
      border-color: var(--border-strong);
      background: var(--surface-hover);
    }
  }
  button:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .danger {
    border-color: var(--danger-border);
  }
  .selected {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .selected.danger {
    border-color: var(--danger-text);
    background: var(--danger-soft);
  }
  .main {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .title {
    font-weight: 600;
  }
  .text {
    color: var(--text-2);
    font-size: var(--text-key);
    line-height: 1.4;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 4px;
  }
  i {
    flex-shrink: 0;
    width: 18px;
    height: 18px;
    margin-top: 2px;
    border: 1.5px solid var(--border-strong);
    border-radius: 50%;
    background: var(--canvas);
  }
  .selected i {
    border: 5px solid var(--accent);
  }
  .selected.danger i {
    border-color: var(--danger-text);
  }
</style>
