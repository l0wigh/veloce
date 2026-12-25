<script lang="ts">
  import { t } from "./messages";
  import { TABS, tabForKey, type TabId } from "./tabs";

  /** The panels are `panel-<tab>`, labelled by `tab-<tab>`. */
  let {
    active,
    issues,
    onselect,
  }: {
    active: TabId;
    /** What there is to correct in each tab. */
    issues: Record<TabId, number>;
    onselect: (tab: TabId) => void;
  } = $props();

  let bar = $state<HTMLElement>();

  function key(event: KeyboardEvent) {
    const to = tabForKey(event.key, active);
    if (!to || event.ctrlKey || event.metaKey || event.altKey) return;
    event.preventDefault();
    onselect(to);
    bar?.querySelector<HTMLElement>(`#tab-${to}`)?.focus();
  }
</script>

<div class="bar" role="tablist" aria-label={t("tabs")} bind:this={bar}>
  {#each TABS as tab (tab)}
    <button
      type="button"
      role="tab"
      id="tab-{tab}"
      aria-controls="panel-{tab}"
      aria-selected={active === tab}
      tabindex={active === tab ? 0 : -1}
      onclick={() => onselect(tab)}
      onkeydown={key}
    >
      <span>{t(`tab_${tab}`)}</span>
      {#if issues[tab]}
        <span class="count" role="img" aria-label={t("tab_issues", { n: issues[tab] })}>{issues[tab]}</span>
      {/if}
    </button>
  {/each}
</div>

<style>
  /* Stays at the top while a long tab scrolls. */
  .bar {
    position: sticky;
    top: 0;
    z-index: 2;
    display: flex;
    gap: var(--space-1);
    border-bottom: var(--hairline) solid var(--border);
    background: var(--canvas);
  }
  button {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-height: var(--touch-target);
    margin-bottom: calc(-1 * var(--hairline));
    padding: var(--space-2) var(--space-3);
    border: 0;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--text-2);
    font-size: var(--text-sm);
    font-weight: 500;
    line-height: 1.25;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) {
    button:hover {
      color: var(--text-1);
    }
  }
  button[aria-selected="true"] {
    border-bottom-color: var(--accent);
    color: var(--accent-text);
  }
  button:focus-visible {
    outline: var(--focus-width) solid var(--accent-focus);
    outline-offset: -2px;
    border-radius: var(--radius-xs);
  }
  .count {
    min-width: 18px;
    padding: 0 5px;
    border: var(--hairline) solid var(--danger-border);
    border-radius: var(--radius-pill);
    background: var(--danger-soft);
    color: var(--danger-text);
    font-size: var(--text-2xs);
    font-weight: 600;
    line-height: 16px;
  }
  /* The four tabs in view, on two lines each, rather than a bar to scroll. */
  @media (max-width: 799px) {
    .bar {
      display: grid;
      grid-template-columns: repeat(4, minmax(0, 1fr));
      gap: 0;
    }
    button {
      flex-direction: column;
      gap: 2px;
      min-width: 0;
      padding: var(--space-2) 2px;
      font-size: var(--text-xs);
    }
  }
</style>
