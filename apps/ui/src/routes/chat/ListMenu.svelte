<script lang="ts">
  import { tick } from "svelte";
  import { DiodeGauge, Icon } from "../../lib/ui";
  import { t as words } from "../../lib/ui/messages";
  import { filterGroups, step, type PickerGroup } from "../../lib/ui/picker";
  import PopupMenu from "./PopupMenu.svelte";

  interface Row {
    value: string;
    label: string;
    /** Lights of a gauge, 0 to 5: shown before the label. */
    level?: number;
  }

  /** A list to choose from in a floating card, with a search field when it is long. */
  let {
    label,
    groups,
    value,
    onchoose,
    onclose,
  }: {
    label: string;
    groups: { label?: string; options: Row[] }[];
    value: string;
    onchoose: (value: string) => void;
    onclose: () => void;
  } = $props();

  const uid = $props.id();
  let query = $state("");
  /** `undefined`: the chosen row; `null`: none, after a search. */
  let activeValue = $state<string | null | undefined>();
  let list = $state<HTMLElement>();

  const all = $derived(groups.flatMap((g) => g.options));
  const searchable = $derived(all.length > 8);
  const filtered = $derived.by(() => {
    let index = 0;
    const found = filterGroups(groups as PickerGroup[], searchable ? query : "") as typeof groups;
    return found.map((group) => ({
      label: group.label,
      options: group.options.map((o) => ({ ...o, index: index++ })),
    }));
  });
  const rows = $derived(filtered.flatMap((g) => g.options));
  const active = $derived(Math.max(0, rows.findIndex((o) => o.value === (activeValue === undefined ? value : activeValue))));
  const activeId = $derived(rows.length ? `${uid}-${active}` : undefined);

  const focus = (node: HTMLElement) => {
    // On a touch screen the keyboard waits for a tap on the search field.
    const touch = matchMedia("(pointer: coarse)").matches;
    const field = touch ? null : node.querySelector<HTMLElement>("input");
    (field ?? node.querySelector<HTMLElement>("[role=listbox]"))?.focus({ preventScroll: true });
    node.querySelector<HTMLElement>(`[aria-selected="true"]`)?.scrollIntoView({ block: "nearest" });
  };

  async function keydown(e: KeyboardEvent) {
    const typing = (e.target as HTMLElement).tagName === "INPUT";
    const next = step(e.key, active, rows.length);
    if (next !== null) {
      e.preventDefault();
      activeValue = rows[next].value;
      await tick();
      list?.querySelector(`[data-index="${next}"]`)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter" || (e.key === " " && !typing)) {
      e.preventDefault();
      if (rows.length) onchoose(rows[active].value);
    } else if (e.key === "Tab") {
      onclose();
    }
  }
</script>

<PopupMenu {label} {onclose}>
  <div class="inner" {@attach focus}>
    {#if searchable}
      <div class="search">
        <Icon name="search" size={16} />
        <input
          type="text"
          role="combobox"
          aria-expanded="true"
          aria-controls="{uid}-list"
          aria-activedescendant={activeId}
          aria-autocomplete="list"
          aria-label={words("search_model")}
          placeholder={words("search_model")}
          autocomplete="off"
          spellcheck="false"
          bind:value={query}
          oninput={() => (activeValue = null)}
          onkeydown={keydown}
        />
      </div>
    {/if}
    <div
      bind:this={list}
      class="list"
      id="{uid}-list"
      role="listbox"
      aria-label={label}
      aria-activedescendant={activeId}
      tabindex="-1"
      onkeydown={keydown}
    >
      {#each filtered as group, g (g)}
        <div role="group" aria-label={group.label}>
          {#if group.label}<div class="heading" aria-hidden="true">{group.label}</div>{/if}
          {#each group.options as option (option.value)}
            <!-- The keys are handled by the list, which holds the focus. -->
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <div
              id="{uid}-{option.index}"
              class="option"
              class:active={option.index === active}
              data-index={option.index}
              role="option"
              tabindex="-1"
              aria-selected={option.value === value}
              onpointermove={() => (activeValue = option.value)}
              onmousedown={(e) => e.preventDefault()}
              onclick={() => onchoose(option.value)}
            >
              {#if option.level !== undefined}<DiodeGauge level={option.level} />{/if}
              <span class="text">{option.label}</span>
              {#if option.value === value}<Icon name="check" size={16} />{/if}
            </div>
          {/each}
        </div>
      {/each}
      {#if rows.length === 0}<p class="none">{words("no_model")}</p>{/if}
    </div>
  </div>
</PopupMenu>

<style>
  .inner {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .search {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: 0 var(--space-3);
    border-bottom: 1px solid var(--border);
    color: var(--text-2);
  }
  .search input {
    flex: 1;
    min-width: 0;
    min-height: var(--touch);
    border: 0;
    outline: none;
    background: none;
    color: var(--text-1);
    font-size: var(--text-field);
  }
  .list {
    min-height: 0;
    padding: var(--space-1);
    overflow-y: auto;
    overscroll-behavior: contain;
    outline: none;
  }
  .heading {
    padding: var(--space-2) var(--space-3) var(--space-1);
    color: var(--text-3);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .option {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: var(--touch);
    padding: 0 var(--space-3);
    border-radius: var(--radius-sm);
    color: var(--text-1);
    font-size: var(--text-md);
    cursor: pointer;
  }
  .option.active {
    background: var(--surface-3);
  }
  .option[aria-selected="true"] {
    color: var(--accent-text);
  }
  .text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .none {
    margin: 0;
    padding: var(--space-3);
    color: var(--text-3);
    font-size: var(--text-sm);
  }
</style>
