<script lang="ts">
  import type { Appearance } from "../../lib/proto/Appearance";
  import {
    ACCENT_COLORS, BODY_COLORS, BRUSHES, cellAt, CHARACTERS, defaultLook, EYE_COLORS, GRID, SILHOUETTES,
    sameLook, withCell, type AvatarState, type Cell,
  } from "../../lib/avatar/look";
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import { BotFrame, Button, Card } from "../../lib/ui";
  import { t } from "./messages";

  // The "Appearance" section: the companion drawn live, shape, colors, grid.
  let {
    name,
    look = $bindable(),
    disabled = false,
  }: { name: string; look: Appearance | undefined; disabled?: boolean } = $props();

  const base = $derived(defaultLook(name || "?"));
  const shown = $derived(look ?? base);
  const drawn = $derived(look !== undefined && !sameLook(look, base));

  let brush = $state<Cell>("1");
  let painting: Cell | null = null;
  let last = "";

  const moods: { state: AvatarState; label: () => string }[] = [
    { state: "idle", label: () => t("state_rest") },
    { state: "stream", label: () => t("state_work") },
    { state: "permission", label: () => t("state_wait") },
    { state: "error", label: () => t("state_error") },
  ];
  const parts = [
    { key: "body", label: () => t("color_body"), colors: BODY_COLORS },
    { key: "accent", label: () => t("color_accent"), colors: ACCENT_COLORS },
    { key: "eyes", label: () => t("color_eyes"), colors: EYE_COLORS },
  ] as const;
  const brushLabel = (c: Cell) =>
    c === "1" ? t("color_body") : c === "2" ? t("color_accent") : c === "3" ? t("color_eyes") : t("brush_erase");
  const brushColor = (c: Cell) =>
    c === "1" ? shown.body : c === "2" ? shown.accent : c === "3" ? shown.eyes : "transparent";

  function shape(rows: readonly string[]) {
    look = { ...shown, grid: [...rows] };
  }
  /** A character: its drawing and its colors, all still editable. */
  function character(c: Appearance) {
    look = { ...c, grid: [...c.grid] };
  }
  function pick(key: "body" | "accent" | "eyes", color: string) {
    look = { ...shown, [key]: color };
  }
  /** The part's color is not one of the palette's: the free key shows it. */
  const isFree = (key: "body" | "accent" | "eyes", colors: readonly string[]) =>
    !colors.some((c) => c.toLowerCase() === shown[key].toLowerCase());
  function put(x: number, y: number, c: Cell) {
    if (cellAt(shown, x, y) === c) return;
    look = { ...shown, grid: withCell(shown.grid, x, y, c) };
  }

  function cellOf(e: PointerEvent): [number, number] | null {
    const el = document.elementFromPoint(e.clientX, e.clientY)?.closest<HTMLElement>("[data-x]");
    return el ? [Number(el.dataset.x), Number(el.dataset.y)] : null;
  }
  function down(e: PointerEvent) {
    if (disabled || e.button > 0) return;
    const at = cellOf(e);
    if (!at) return;
    e.preventDefault();
    try {
      // Keeps the drag when the finger leaves the grid; not every pointer can be captured.
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    } catch {
      // The drag still follows the pointer over the grid.
    }
    // Touching a cell of the brush's color erases it, as a toggle does.
    painting = cellAt(shown, ...at) === brush ? "." : brush;
    last = at.join(",");
    put(at[0], at[1], painting);
  }
  function move(e: PointerEvent) {
    if (painting === null) return;
    const at = cellOf(e);
    if (!at || at.join(",") === last) return;
    last = at.join(",");
    put(at[0], at[1], painting);
  }
  function up() {
    painting = null;
  }

  // Keyboard: arrows move, Space or Enter paints.
  let cursor = $state<[number, number]>([0, 0]);
  function key(e: KeyboardEvent) {
    const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (d) {
      e.preventDefault();
      cursor = [Math.min(GRID - 1, Math.max(0, cursor[0] + d[0])), Math.min(GRID - 1, Math.max(0, cursor[1] + d[1]))];
      queueMicrotask(() =>
        (e.currentTarget as HTMLElement).querySelector<HTMLElement>(`[data-x="${cursor[0]}"][data-y="${cursor[1]}"]`)?.focus(),
      );
    } else if (e.key === " " || e.key === "Enter") {
      e.preventDefault();
      if (!disabled) put(cursor[0], cursor[1], cellAt(shown, ...cursor) === brush ? "." : brush);
    }
  }
  const fill = (c: Cell) => (c === "1" ? shown.body : c === "2" ? shown.accent : c === "3" ? shown.eyes : "");
  const what = (c: Cell) => (c === "." ? t("cell_empty") : brushLabel(c));
</script>

<Card>
  <div class="stack" data-testid="appearance">
    <div class="head">
      <h3>{t("appearance")}</h3>
      {#if !disabled}
        <Button small onclick={() => (look = undefined)} disabled={!look} title={t("reset_look_hint")}>
          {t("reset_look")}
        </Button>
      {/if}
    </div>
    <small class="muted">{look ? t("appearance_hint") : t("look_default")}</small>

    <div class="states" role="group" aria-label={t("preview")}>
      {#each moods as m (m.state)}
        <div class="mood" data-state={m.state}>
          <BotFrame size="lg" look={shown}><Avatar bot={name || "?"} look={shown} state={m.state} size={28} /></BotFrame>
          <span>{m.label()}</span>
        </div>
      {/each}
    </div>

    <div class="studio">
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        class="grid"
        class:disabled
        role="group"
        aria-label={t("grid")}
        onpointerdown={down}
        onpointermove={move}
        onpointerup={up}
        onpointercancel={up}
        onkeydown={key}
      >
        {#each Array.from({ length: GRID * GRID }, (_, i) => i) as i (i)}
          {@const x = i % GRID}
          {@const y = Math.floor(i / GRID)}
          {@const c = cellAt(shown, x, y)}
          <button
            type="button"
            class="cell"
            data-x={x}
            data-y={y}
            data-cell={c}
            tabindex={x === cursor[0] && y === cursor[1] ? 0 : -1}
            aria-label={t("cell", { x: x + 1, y: y + 1, what: what(c) })}
            style:background={fill(c) || undefined}
            onfocus={() => (cursor = [x, y])}
            {disabled}
          ></button>
        {/each}
      </div>

      <div class="side">
        <div class="field">
          <span class="lbl">{t("shapes")}</span>
          <div class="row">
            {#each SILHOUETTES as s, n (s.id)}
              <button
                type="button"
                class="shape"
                class:on={shown.grid.join() === s.rows.join()}
                aria-label={t("shape", { n: n + 1 })}
                aria-pressed={shown.grid.join() === s.rows.join()}
                onclick={() => shape(s.rows)}
                {disabled}
              >
                <BotFrame size="lg" look={shown}>
                  <Avatar bot={name || "?"} look={{ ...shown, grid: [...s.rows] }} size={28} />
                </BotFrame>
              </button>
            {/each}
          </div>
        </div>

        <div class="field">
          <span class="lbl">{t("characters")}</span>
          <div class="row">
            {#each CHARACTERS as c (c.id)}
              {@const label = t(`char_${c.id}` as Parameters<typeof t>[0])}
              <button
                type="button"
                class="shape"
                class:on={sameLook(shown, c.look)}
                aria-label={label}
                title={label}
                aria-pressed={sameLook(shown, c.look)}
                onclick={() => character(c.look)}
                {disabled}
              >
                <BotFrame size="lg" look={c.look}>
                  <Avatar bot={name || "?"} look={c.look} size={28} />
                </BotFrame>
              </button>
            {/each}
          </div>
        </div>

        <div class="field">
          <span class="lbl">{t("palette")}</span>
          {#each parts as part (part.key)}
            <div class="row" role="group" aria-label={part.label()}>
              <span class="part">{part.label()}</span>
              {#each part.colors as color (color)}
                <button
                  type="button"
                  class="swatch"
                  class:on={shown[part.key].toLowerCase() === color.toLowerCase()}
                  style:background={color}
                  aria-label={t("color_pick", { part: part.label(), color })}
                  aria-pressed={shown[part.key].toLowerCase() === color.toLowerCase()}
                  onclick={() => pick(part.key, color)}
                  {disabled}
                ></button>
              {/each}
              <!-- Any color: the system's picker. The key shows the color when it is not in the palette. -->
              <label
                class="swatch free"
                class:on={isFree(part.key, part.colors)}
                class:disabled
                style:background={isFree(part.key, part.colors) ? shown[part.key] : undefined}
                title={t("color_free", { part: part.label() })}
              >
                <input
                  type="color"
                  value={shown[part.key].toLowerCase()}
                  aria-label={t("color_free", { part: part.label() })}
                  oninput={(e) => pick(part.key, e.currentTarget.value.toUpperCase())}
                  {disabled}
                />
              </label>
            </div>
          {/each}
        </div>

        <div class="field">
          <span class="lbl">{t("brush")}</span>
          <div class="row" role="radiogroup" aria-label={t("brush")}>
            {#each BRUSHES as b (b)}
              <Button
                small
                variant={brush === b ? "selected" : "standard"}
                role="radio"
                aria-checked={brush === b}
                onclick={() => (brush = b)}
                {disabled}
              >
                <span class="dot" class:erase={b === "."} style:background={brushColor(b)}></span>
                {brushLabel(b)}
              </Button>
            {/each}
          </div>
        </div>
      </div>
    </div>
  </div>
</Card>

<style>
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }
  h3 {
    font-size: var(--text-md);
    letter-spacing: normal;
  }
  .states {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: var(--space-2);
    padding: var(--space-3) var(--space-2);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface);
  }
  .mood {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
    font-size: var(--text-2xs);
    color: var(--text-2);
    text-align: center;
  }
  .studio {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-4);
    align-items: flex-start;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(12, 1fr);
    gap: var(--cell-gap);
    padding: 6px;
    border-radius: var(--frame-radius-grid);
    background: var(--recessed);
    border: 1px solid var(--border-strong);
    width: min(100%, 336px);
    aspect-ratio: 1 / 1;
    box-sizing: border-box;
    touch-action: none;
    user-select: none;
    flex-shrink: 0;
  }
  .cell {
    all: unset;
    box-sizing: border-box;
    width: 100%;
    height: 100%;
    border-radius: 1.5px;
    background: var(--cell-empty);
    cursor: crosshair;
  }
  .cell:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }
  .disabled .cell {
    cursor: default;
  }
  .side {
    flex: 1;
    min-width: 190px;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .lbl {
    font-size: var(--text-xs);
    font-weight: 500;
    color: var(--text-2);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .part {
    width: 52px;
    font-size: var(--text-xs);
    color: var(--text-2);
  }
  .swatch {
    position: relative;
    width: 24px;
    height: 24px;
    padding: 0;
    border-radius: var(--radius-sm);
    border: 2px solid transparent;
    cursor: pointer;
  }
  /* The tap area is 40px, the key is not. */
  .swatch::after {
    content: "";
    position: absolute;
    left: 50%;
    top: 50%;
    width: var(--touch-target);
    height: var(--touch-target);
    transform: translate(-50%, -50%);
  }
  .swatch.on {
    border-color: var(--text-1);
  }
  /* The free color: a rainbow key until a color of its own is chosen. */
  .swatch.free {
    box-sizing: border-box;
    display: inline-block;
    background: conic-gradient(var(--avatar-4), var(--avatar-3), var(--avatar-2), var(--avatar-1), var(--avatar-6), var(--avatar-4));
  }
  .swatch.free.disabled {
    cursor: default;
    opacity: 0.6;
  }
  .swatch.free input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: inherit;
    border: 0;
    padding: 0;
    /* Invisible, but iOS zooms on any field under 16px when it is touched. */
    font-size: 16px;
  }
  .swatch.free:focus-within {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .swatch:focus-visible,
  .shape:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .shape {
    all: unset;
    cursor: pointer;
    border-radius: var(--frame-radius-lg);
  }
  .shape.on :global(.bot-frame) {
    border-color: var(--accent);
  }
  .dot {
    display: inline-block;
    width: 10px;
    height: 10px;
    border-radius: 2px;
    margin-right: 6px;
  }
  .dot.erase {
    border: 1px dashed var(--text-2);
  }
</style>
