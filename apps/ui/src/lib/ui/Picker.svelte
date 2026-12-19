<script lang="ts">
  import { tick, untrack } from "svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import { t } from "./messages";
  import { filterGroups, step, type PickerGroup } from "./picker";

  /** A pill that opens a list over itself, the chosen row falling on the pill. */
  let {
    value,
    groups,
    label,
    icon,
    disabled = false,
    onchange,
  }: {
    value: string;
    groups: PickerGroup[];
    label: string;
    icon?: IconName;
    disabled?: boolean;
    onchange: (value: string) => void;
  } = $props();

  const uid = $props.id();
  /** Kept between the window and the panel. */
  const MARGIN = 8;

  let open = $state(false);
  /** Stays in the page while it folds back. */
  let shown = $state(false);
  let query = $state("");
  let activeValue = $state("");
  let mark = $state<number | null>(null);
  let trigger = $state<HTMLButtonElement>();
  let panel = $state<HTMLDivElement>();

  const all = $derived(groups.flatMap((g) => g.options));
  const current = $derived(all.find((o) => o.value === value)?.label ?? value);
  const searchable = $derived(all.length > 8);
  const filtered = $derived.by(() => {
    let index = 0;
    return filterGroups(groups, searchable ? query : "").map((group) => ({
      label: group.label,
      options: group.options.map((o) => ({ ...o, index: index++ })),
    }));
  });
  const rows = $derived(filtered.flatMap((g) => g.options));
  const active = $derived(Math.max(0, rows.findIndex((o) => o.value === activeValue)));
  const activeId = $derived(rows.length ? `${uid}-${active}` : undefined);

  // The CSS switch does not reach `animate()`: both preferences are read here.
  const still = () =>
    document.documentElement.dataset.motion === "reduced" ||
    matchMedia("(prefers-reduced-motion: reduce)").matches;
  const row = (index: number) => panel?.querySelector<HTMLElement>(`[data-index="${index}"]`);

  /** The shape of the pill, as a clip of the panel. */
  function pill(): string {
    const p = panel!.getBoundingClientRect();
    const b = trigger!.getBoundingClientRect();
    const side = (n: number) => `${Math.max(0, n)}px`;
    return `inset(${side(b.top - p.top)} ${side(p.right - b.right)} ${side(p.bottom - b.bottom)} ${side(b.left - p.left)} round ${b.height / 2}px)`;
  }
  const whole = () => `inset(0px 0px 0px 0px round ${getComputedStyle(panel!).borderRadius})`;

  /** The chosen row on the pill, then everything back inside the window. */
  function place() {
    if (!panel || !trigger) return;
    const view = window.visualViewport;
    const top0 = view?.offsetTop ?? 0;
    const height = view?.height ?? window.innerHeight;
    const width = document.documentElement.clientWidth;
    panel.style.maxHeight = `${height - 2 * MARGIN}px`;
    panel.style.top = "0px";
    panel.style.bottom = "auto";
    const list = panel.querySelector<HTMLElement>("[role=listbox]")!;
    const chosen = row(Math.max(0, rows.findIndex((o) => o.value === value)));
    if (chosen) list.scrollTop = chosen.offsetTop - (list.clientHeight - chosen.offsetHeight) / 2;
    const b = trigger.getBoundingClientRect();
    const p = panel.getBoundingClientRect();
    const c = chosen?.getBoundingClientRect();
    const offset = c ? c.top - p.top + c.height / 2 : p.height / 2;
    const within = (n: number, from: number, to: number) => Math.max(from, Math.min(n, to));
    const left = within(b.left - 6, MARGIN, width - p.width - MARGIN);
    const top = within(
      b.top + b.height / 2 - offset,
      top0 + MARGIN,
      top0 + height - p.height - MARGIN,
    );
    // Held back by the window: the list scrolls, as far as it can, to meet the pill.
    if (chosen) list.scrollTop += top + offset - (b.top + b.height / 2);
    panel.style.left = `${left}px`;
    // Low on the screen, the bottom edge holds while the search shortens the list.
    if (b.top > top0 + height / 2) {
      panel.style.top = "auto";
      panel.style.bottom = `${window.innerHeight - top - p.height}px`;
    } else {
      panel.style.top = `${top}px`;
    }
  }

  function focusInside() {
    // On a touch screen, the keyboard waits for a tap on the search field.
    const touch = matchMedia("(pointer: coarse)").matches;
    const field = touch ? null : panel?.querySelector<HTMLElement>("input");
    (field ?? panel?.querySelector<HTMLElement>("[role=listbox]"))?.focus({ preventScroll: true });
  }

  function unfold() {
    place();
    if (!still()) {
      panel!.animate([{ clipPath: pill() }, { clipPath: whole() }], {
        duration: 420,
        easing: "cubic-bezier(0.22, 1.15, 0.36, 1)",
      });
    }
    focusInside();
  }

  const appear = (node: HTMLDivElement) =>
    untrack(() => {
      panel = node;
      // In the top layer: no ancestor clips it, or moves what `fixed` means.
      node.showPopover();
      unfold();
    });

  async function show() {
    if (disabled || open) return;
    query = "";
    activeValue = value;
    mark = null;
    open = true;
    if (!shown) {
      shown = true;
      return;
    }
    // Caught while folding back.
    for (const a of panel!.getAnimations()) a.cancel();
    await tick();
    unfold();
  }

  function close(focus: boolean) {
    if (!open) return;
    open = false;
    if (focus) trigger?.focus();
    if (!panel || still()) {
      shown = false;
      return;
    }
    const folding = panel.animate(
      [
        { clipPath: whole(), opacity: 1 },
        { opacity: 1, offset: 0.6 },
        { clipPath: pill(), opacity: 0 },
      ],
      { duration: 360, easing: "cubic-bezier(0.32, 0.72, 0, 1)", fill: "forwards" },
    );
    folding.onfinish = () => (shown = false);
  }

  function choose(chosen: string) {
    if (chosen !== value) onchange(chosen);
    close(true);
  }

  function keydown(e: KeyboardEvent) {
    if (e.isComposing) return;
    const to = step(e.key, active, rows.length);
    const typing = e.target instanceof HTMLInputElement;
    if (to !== null) {
      e.preventDefault();
      activeValue = rows[to].value;
      const list = panel!.querySelector<HTMLElement>("[role=listbox]")!;
      const next = row(to)!;
      if (to === 0) list.scrollTop = 0;
      else if (next.offsetTop < list.scrollTop) list.scrollTop = next.offsetTop;
      else {
        const below = next.offsetTop + next.offsetHeight - list.clientHeight;
        if (below > list.scrollTop) list.scrollTop = below;
      }
    } else if (e.key === "Enter" || (e.key === " " && !typing)) {
      e.preventDefault();
      if (rows.length) choose(rows[active].value);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === "Tab") {
      // From the pill, the browser goes on to the next control.
      close(true);
    }
  }

  // The surface under the active row follows it.
  $effect(() => {
    void filtered;
    const index = active;
    if (open && panel) mark = row(index)?.offsetTop ?? null;
  });

  $effect(() => {
    if (disabled) untrack(() => close(false));
  });

  $effect(() => {
    if (!open) return;
    let width = window.innerWidth;
    const outside = (e: Event) => {
      const node = e.target as Node;
      if (!panel?.contains(node) && !trigger?.contains(node)) close(false);
    };
    // Only what moves the pill: a reply scrolling by leaves the panel open.
    const scrolled = (e: Event) => {
      if (trigger && (e.target as Node).contains(trigger)) close(false);
    };
    // A new width closes; a height that changes alone is the keyboard.
    const resized = () => {
      if (window.innerWidth !== width) close(false);
      else place();
      width = window.innerWidth;
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("scroll", scrolled, true);
    window.addEventListener("resize", resized);
    window.visualViewport?.addEventListener("resize", resized);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("scroll", scrolled, true);
      window.removeEventListener("resize", resized);
      window.visualViewport?.removeEventListener("resize", resized);
    };
  });
</script>

<div class="picker">
  <span class="caption">{label}</span>
  <button
    bind:this={trigger}
    type="button"
    class="trigger"
    aria-haspopup="listbox"
    aria-expanded={open}
    aria-label="{label}: {current}"
    title="{label}: {current}"
    {disabled}
    onclick={() => (open ? close(true) : void show())}
    onkeydown={(e) => {
      if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
      e.preventDefault();
      void show();
    }}
  >
    {#if icon}<Icon name={icon} size={14} />{/if}
    {#key value}<span class="name">{current}</span>{/key}
    <span class="chevrons"><Icon name="chevrons-up-down" size={14} /></span>
  </button>

  {#if shown}
    <div class="panel" popover="manual" inert={!open} {@attach appear}>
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
            aria-label={t("search_model")}
            placeholder={t("search_model")}
            autocomplete="off"
            spellcheck="false"
            bind:value={query}
            oninput={() => (activeValue = "")}
            onkeydown={keydown}
          />
        </div>
      {/if}
      <div
        class="list"
        id="{uid}-list"
        role="listbox"
        aria-label={label}
        aria-activedescendant={activeId}
        tabindex="-1"
        onkeydown={keydown}
      >
        {#if mark !== null && rows.length}
          <div class="mark" aria-hidden="true" style:transform="translateY({mark}px)"></div>
        {/if}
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
                onclick={() => choose(option.value)}
              >
                <span>{option.label}</span>
                {#if option.value === value}<Icon name="check" size={16} />{/if}
              </div>
            {/each}
          </div>
        {/each}
        {#if rows.length === 0}<p class="none">{t("no_model")}</p>{/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .picker {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-1);
    min-width: 0;
  }
  .caption {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .trigger::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 0;
    right: 0;
    height: var(--touch-target);
    transform: translateY(-50%);
  }
  .trigger {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    max-width: 100%;
    height: 32px;
    padding: 0 var(--space-2) 0 calc(var(--space-2) + 2px);
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    background: none;
    color: color-mix(in srgb, var(--text-1) 90%, transparent);
    font-size: var(--text-sm);
    font-weight: 500;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) {
    .trigger:hover:enabled {
      background: var(--surface-1);
    }
  }
  .trigger:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .name {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    animation: appear 200ms;
  }
  @keyframes appear {
    from {
      opacity: 0;
    }
  }
  .chevrons {
    display: flex;
    opacity: 0.45;
  }

  .panel {
    position: fixed;
    inset: auto;
    flex-direction: column;
    width: min(288px, calc(100% - 16px));
    margin: 0;
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-panel);
    background: var(--surface-1);
    color: var(--text-1);
    box-shadow: var(--float-shadow);
  }
  /* Not on `.panel` alone: a closed popover stays hidden. */
  .panel:popover-open {
    display: flex;
  }
  .search {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: var(--space-2);
    height: 40px;
    padding: 0 var(--space-3);
    border-bottom: 1px solid var(--border);
    color: var(--text-2);
  }
  input {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: 0;
    outline: none;
    background: none;
    color: var(--text-1);
    font-size: var(--text-sm);
  }
  /* Below 16px, iOS zooms into the field. */
  @media (pointer: coarse) {
    input {
      font-size: 16px;
    }
  }
  .list {
    position: relative;
    min-height: 0;
    max-height: 320px;
    padding: 6px;
    overflow-y: auto;
    overscroll-behavior: contain;
    outline: none;
    scrollbar-width: none;
  }
  .list::-webkit-scrollbar {
    display: none;
  }
  .mark {
    position: absolute;
    top: 0;
    right: 6px;
    left: 6px;
    height: 36px;
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    transition: transform 180ms cubic-bezier(0.22, 1, 0.36, 1);
  }
  .heading {
    padding: var(--space-2) var(--space-2) var(--space-1);
    color: var(--text-3);
    font-size: var(--text-2xs);
    font-weight: 600;
  }
  .option {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    height: 36px;
    padding: 0 var(--space-2);
    border-radius: var(--radius-sm);
    color: color-mix(in srgb, var(--text-1) 65%, transparent);
    font-size: var(--text-sm);
    font-weight: 500;
    cursor: pointer;
  }
  .option.active {
    color: color-mix(in srgb, var(--text-1) 90%, transparent);
  }
  .option span {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .none {
    padding: var(--space-3) var(--space-2);
    color: var(--text-2);
    font-size: var(--text-sm);
  }

  @media (max-width: 799px) {
    .trigger {
      height: 28px;
      padding-left: var(--space-2);
      font-size: var(--text-xs);
    }
    .trigger :global(svg) {
      width: 12px;
      height: 12px;
    }
  }
</style>
