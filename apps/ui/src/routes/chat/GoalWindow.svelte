<script lang="ts">
  import { conversations } from "../../lib/stores";
  import type { DraftFile } from "../../lib/stores/drafts.svelte";
  import { Button, Icon, Modal, PixelIcon, showError } from "../../lib/ui";
  import AttachmentList from "./AttachmentList.svelte";
  import { capText, defaults, MAX_OBJECTIVE, minutesText, PRESETS, read, request, type Problem, type Row } from "./goals";
  import { t } from "./messages";

  /**
   * "Start the goal": always opened by `/goal` or the menu. Ready with the
   * defaults (20 turns, no cap, no time): "Start" has the focus, so Enter starts
   * at once. One row per setting, its value in green on the right; a touch
   * unfolds the choices, "Other…" included. No native number field.
   */
  let {
    id,
    objective = "",
    planVersion,
    files = [],
    onattach,
    onclose,
    onstarted,
  }: {
    id: number;
    /** What was typed after `/goal`; empty: it is asked here. */
    objective?: string;
    /** Opened from a proposed plan: Start approves that version and starts the goal. */
    planVersion?: number;
    /** The files of the message being written: they leave with the objective. */
    files?: DraftFile[];
    /** Chooses more of them; absent, the goal takes none. */
    onattach?: () => void;
    onclose: () => void;
    /** `sent`: the keys of the files that left. */
    onstarted: (sent: number[]) => void;
  } = $props();

  // The window starts from what it was given; it is not tied to it afterwards.
  // svelte-ignore state_referenced_locally
  let text = $state(objective.trim());
  let limits = $state(defaults());
  let unfolded = $state<Row | null>(null);
  let busy = $state(false);

  const rows: Row[] = ["turns", "cap", "minutes"];
  const reading = $derived(Object.fromEntries(rows.map((r) => [r, read(limits, r)])) as Record<Row, ReturnType<typeof read>>);
  const wrong = $derived(rows.some((r) => reading[r].problem));
  const tooLong = $derived(text.length > MAX_OBJECTIVE);
  // As for a message: it waits for the uploads, and a failed one is removed by hand.
  const uploaded = $derived(files.every((f) => f.id));
  const ready = $derived(!busy && !wrong && text.trim() !== "" && !tooLong && uploaded);

  const title = (row: Row) => t(`goal_${row}` as "goal_turns");
  const tag = (row: Row) => t(`goal_${row}_tag` as "goal_turns_tag");
  const none = (row: Row) => t(row === "cap" ? "goal_none_cap" : "goal_none_minutes");
  const label = (row: Row, v: number) =>
    row === "turns" ? t("goal_turns_value", { n: v }) : row === "cap" ? capText(v) : minutesText(v);
  const problemText = (p: Problem) => t(`goal_err_${p}` as "goal_err_turns");

  function choose(row: Row, value: number | null) {
    limits.other[row] = false;
    limits[row] = value;
  }
  function other(row: Row) {
    limits.other[row] = true;
  }
  /** The typed value is on show only once something was typed, or for turns (always on). */
  const shown = (row: Row) => {
    const p = reading[row].problem;
    return p && (limits.text[row] !== "" || row === "turns") ? p : null;
  };

  const parts = $derived.by(() => {
    const out = [t("goal_turns_value", { n: reading.turns.value ?? "?" })];
    if (reading.cap.value !== null) out.push(capText(reading.cap.value));
    if (reading.minutes.value !== null) out.push(minutesText(reading.minutes.value));
    return out.join(" · ");
  });

  async function start() {
    const asked = request(limits);
    if (!ready || !asked) return;
    busy = true;
    // More may be attached while these leave.
    const sent = [...files];
    try {
      const ids = sent.map((f) => f.id!);
      await conversations.startGoal(id, text.trim(), asked, planVersion, ids);
      onstarted(sent.map((f) => f.key));
    } catch (e) {
      showError(e);
      busy = false;
    }
  }

  /** Gives the focus to what the human types, or to "Start" when all is ready. */
  const focus = (el: HTMLElement) => el.focus({ preventScroll: true });
</script>

<Modal title={t("goal_window")} {onclose}>
  <form
    class="window"
    onsubmit={(e) => {
      e.preventDefault();
      void start();
    }}
  >
    <p class="hint">{t("goal_window_hint")}</p>

    {#if objective.trim() === ""}
      <label class="ask">
        <span class="label">{t("goal_objective_label")}</span>
        <!-- svelte-ignore a11y_autofocus -->
        <textarea rows="3" bind:value={text} maxlength={MAX_OBJECTIVE} autofocus></textarea>
      </label>
    {:else}
      <p class="strip" title={text}><b>{t("goal_objective")}</b><span>{text}</span></p>
    {/if}

    {#if onattach}
      <div class="files">
        {#if files.length}<AttachmentList {id} {files} sending={busy} />{/if}
        <Button small disabled={busy} onclick={onattach}><PixelIcon name="clip" /> {t("attach")}</Button>
      </div>
    {/if}

    <div class="rows">
      {#each rows as row (row)}
        {@const r = reading[row]}
        {@const problem = shown(row)}
        {@const open = unfolded === row}
        <div class="item" class:open>
          <button
            type="button"
            class="head"
            aria-expanded={open}
            data-row={row}
            onclick={() => (unfolded = open ? null : row)}
          >
            <span class="l">{title(row)}<small>{tag(row)}</small></span>
            {#if problem}
              <span class="r bad">{t("goal_error")}<Icon name="chevron" size={14} /></span>
            {:else}
              <span class="r" class:none={r.value === null}>
                {r.value === null ? none(row) : label(row, r.value)}<Icon name="chevron" size={14} />
              </span>
            {/if}
          </button>
          {#if open}
            <div class="choices" role="radiogroup" aria-label={title(row)}>
              {#if row !== "turns"}
                <button
                  type="button"
                  class="choice"
                  role="radio"
                  aria-checked={!limits.other[row] && limits[row] === null}
                  onclick={() => choose(row, null)}
                >
                  <span>{none(row)}</span><Icon name="check" size={16} />
                </button>
              {/if}
              {#each PRESETS[row] as v (v)}
                <button
                  type="button"
                  class="choice"
                  role="radio"
                  aria-checked={!limits.other[row] && limits[row] === v}
                  onclick={() => choose(row, v)}
                >
                  <span>{label(row, v)}</span><Icon name="check" size={16} />
                </button>
              {/each}
              <button type="button" class="choice" role="radio" aria-checked={limits.other[row]} onclick={() => other(row)}>
                <span>{t("goal_other")}</span><Icon name="check" size={16} />
              </button>
              {#if limits.other[row]}
                <div class="other">
                  <label>
                    <span class="label">{t(`goal_other_${row}` as "goal_other_turns")}</span>
                    <input
                      type="text"
                      inputmode={row === "cap" ? "decimal" : "numeric"}
                      autocomplete="off"
                      placeholder={t(`goal_example_${row}` as "goal_example_turns")}
                      aria-invalid={!!problem}
                      bind:value={limits.text[row]}
                      {@attach focus}
                    />
                  </label>
                  {#if row === "minutes"}
                    <select aria-label={t("goal_unit")} bind:value={limits.unit}>
                      <option value="min">min</option>
                      <option value="h">h</option>
                    </select>
                  {/if}
                </div>
                {#if problem}
                  <p class="err" role="alert"><Icon name="alert" size={14} />{problemText(problem)}</p>
                {/if}
              {/if}
            </div>
          {/if}
        </div>
      {/each}
    </div>
    <p class="hint">{t("goal_cap_help")}</p>

    <div class="foot">
      <span class="sum">{wrong ? t("goal_fix") : t("goal_summary", { parts })}</span>
      <div class="btns">
        <Button onclick={onclose}>{t("goal_cancel")}</Button>
        <Button type="submit" variant="primary" {busy} disabled={!ready} autofocus={objective.trim() !== ""}>
          <Icon name="target" size={14} />{t("goal_start")}
        </Button>
      </div>
    </div>
  </form>
</Modal>

<style>
  .window {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
  }
  .hint {
    color: var(--text-2);
    font-size: var(--text-xs);
    line-height: 1.45;
  }
  .strip {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    min-width: 0;
    padding: 8px 10px;
    border: 1px solid var(--accent-border);
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
    font-size: var(--text-sm);
  }
  .strip b {
    flex-shrink: 0;
    color: var(--accent-text);
    font-size: var(--text-xs);
  }
  .strip span {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .files {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-2);
    min-width: 0;
  }
  .ask {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .label {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  textarea,
  input,
  select {
    min-height: var(--touch);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    box-shadow: var(--recess-shadow);
    color: var(--text-1);
    font: inherit;
    font-size: var(--text-field);
  }
  textarea {
    width: 100%;
    resize: vertical;
  }
  input {
    width: 100%;
  }
  textarea:focus,
  input:focus,
  select:focus {
    border-color: var(--accent);
    outline: none;
  }
  input[aria-invalid="true"] {
    border-color: var(--danger);
  }
  .rows {
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-md);
    background: var(--surface-2);
  }
  .item + .item {
    border-top: 1px solid var(--line);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    width: 100%;
    min-height: 52px;
    padding: 8px 14px;
    border: 0;
    background: none;
    color: var(--text-1);
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) {
    .head:hover {
      background: var(--surface-1);
    }
  }
  .head:focus-visible,
  .choice:focus-visible {
    outline: 2px solid var(--accent-focus);
    outline-offset: -2px;
  }
  .l {
    font-size: var(--text-md);
    font-weight: 550;
  }
  .l small {
    display: block;
    color: var(--text-3);
    font-size: var(--text-xs);
    font-weight: 400;
  }
  .r {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    color: var(--accent-text);
    font-size: var(--text-md);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .r.none {
    color: var(--text-3);
    font-weight: 450;
  }
  .r.bad {
    color: var(--danger);
  }
  .r :global(svg) {
    color: var(--text-3);
  }
  .open .r :global(svg) {
    transform: rotate(90deg);
  }
  .choices {
    padding: 4px 6px 10px;
    border-top: 1px solid var(--line);
    background: var(--surface-1);
  }
  .choice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    min-height: 44px;
    padding: 0 10px;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-1);
    font: inherit;
    font-size: var(--text-md);
    font-variant-numeric: tabular-nums;
    text-align: left;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) {
    .choice:hover {
      background: var(--surface-3);
    }
  }
  .choice :global(svg) {
    visibility: hidden;
    color: var(--accent-text);
  }
  .choice[aria-checked="true"] {
    color: var(--accent-text);
    font-weight: 600;
  }
  .choice[aria-checked="true"] :global(svg) {
    visibility: visible;
  }
  .other {
    display: flex;
    align-items: flex-end;
    gap: var(--space-2);
    padding: 6px 10px 0;
  }
  .other label {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }
  .err {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px 0;
    color: var(--danger);
    font-size: var(--text-xs);
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 10px;
  }
  .sum {
    flex: 1;
    min-width: 0;
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .btns {
    display: flex;
    gap: var(--space-2);
  }
  @media (max-width: 520px) {
    .foot {
      flex-direction: column;
      align-items: stretch;
    }
    .btns {
      display: grid;
      grid-template-columns: 1fr 1.4fr;
    }
    .btns :global(.key) {
      min-height: 44px;
      font-size: var(--text-md);
    }
  }
</style>
