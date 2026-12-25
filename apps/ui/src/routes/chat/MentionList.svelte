<script lang="ts">
  import type { Entry } from "./mentions";
  import { t } from "./messages";

  /**
   * The floating list of `@` and `/`. The focus stays in the message field: it
   * names the row that is chosen by `aria-activedescendant`.
   */
  let {
    id,
    entries,
    active,
    onpick,
  }: {
    /** Prefix of the ids of the rows. */
    id: string;
    entries: Entry[];
    active: number;
    onpick: (entry: Entry) => void;
  } = $props();

  const titles = { bot: "mention_bots", file: "mention_files", skill: "mention_skills" } as const;

  // Under one heading each, in the order they came.
  const groups = $derived.by(() => {
    const out: { kind: Entry["kind"]; rows: { entry: Entry; n: number }[] }[] = [];
    entries.forEach((entry, n) => {
      let group = out.find((g) => g.kind === entry.kind);
      if (!group) out.push((group = { kind: entry.kind, rows: [] }));
      group.rows.push({ entry, n });
    });
    return out;
  });

  const into = (node: HTMLElement) => {
    $effect(() => {
      node.querySelector(`#${id}-${active}`)?.scrollIntoView({ block: "nearest" });
    });
  };
</script>

<!-- The mouse must not take the focus from the field. -->
<div class="card" role="presentation" onmousedown={(e) => e.preventDefault()}>
  <div class="list" {id} role="listbox" aria-label={t("mention_list")} {@attach into}>
    {#each groups as group (group.kind)}
      <div role="group" aria-label={t(titles[group.kind])}>
        <div class="head" aria-hidden="true">{t(titles[group.kind])}</div>
        {#each group.rows as { entry, n } (n)}
          <div
            id="{id}-{n}"
            class="row"
            class:active={n === active}
            role="option"
            aria-selected={n === active}
            tabindex="-1"
            onclick={() => onpick(entry)}
            onkeydown={() => {}}
          >
            <span class="name">{entry.label}</span>
            {#if entry.detail}<span class="detail">{entry.detail}</span>{/if}
          </div>
        {/each}
      </div>
    {/each}
  </div>
</div>

<style>
  /* The same floating card as the menus of the prompt, as wide as the field. */
  .card {
    position: absolute;
    bottom: calc(100% + var(--bar-gap));
    left: 0;
    right: 0;
    z-index: 3;
    padding: var(--space-1);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-float);
    background: var(--card);
    box-shadow: var(--float-shadow);
  }
  /* Six rows, then it scrolls. */
  .list {
    --row: 32px;
    max-height: calc(6 * var(--row) + 24px);
    overflow-y: auto;
    overscroll-behavior: contain;
  }
  .head {
    padding: var(--space-1) var(--space-2) 2px;
    color: var(--text-3);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--row);
    padding: 0 var(--space-2);
    border-radius: var(--radius-sm);
    color: var(--text-1);
    font-size: var(--text-ui);
    cursor: pointer;
  }
  .row.active {
    background: var(--card-hover);
  }
  .name {
    flex-shrink: 0;
    max-width: 100%;
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: 0.9em;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail {
    min-width: 0;
    overflow: hidden;
    color: var(--text-3);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @media (pointer: coarse) {
    .list {
      --row: var(--touch);
    }
  }
</style>
