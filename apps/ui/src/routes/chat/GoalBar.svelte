<script lang="ts">
  import { untrack } from "svelte";
  import type { GoalState } from "../../lib/proto/GoalState";
  import { conversations } from "../../lib/stores";
  import { BusyBars, Button, DiodeGauge, Icon, showError } from "../../lib/ui";
  import BarFrame from "./BarFrame.svelte";
  import { floating } from "./floating.svelte";
  import { visible } from "../permissions/visible";
  import { capText, elapsedText, level, liveElapsed, minutesText, money, standing, subscription } from "./goals";
  import { t } from "./messages";

  /**
   * The bar above the prompt while the goal works, waits (for an answer, for
   * work in the background) or is paused: one line like the calls bar, folded; opened, the whole goal and
   * its keys. `awaiting`: the last turn asked questions, so the loop waits.
   */
  let {
    id,
    bot,
    goal,
    awaiting,
  }: { id: number; bot: string; goal: GoalState | undefined; awaiting: boolean } = $props();

  const mode = $derived(standing(goal, awaiting));
  const paused = $derived(goal?.phase === "paused");
  let open = $state(false);
  // One floating card at a time, as the calls and the prompt.
  $effect(() => {
    const shown = floating.open === "goal";
    untrack(() => {
      if (!shown) open = false;
    });
  });
  const toggle = () => {
    open = !open;
    if (open) floating.open = "goal";
    else if (floating.open === "goal") floating.open = null;
  };

  // Working time, live: the server adds a turn only when it ends, so while the
  // loop runs the time since the state last received is added here. The start
  // of the turn is not in the state (`started_ms` is that of the goal), but the
  // server tells the goal at the start of each turn and at its end: the moment
  // of reception stands for it. Anchored again when the turn, the server's
  // time or the running state changes, not on any new object of the same state.
  const running = $derived(mode === "run");
  const anchorKey = $derived(goal ? `${goal.turn}:${goal.elapsed_ms}:${running}` : "");
  let since = $state(Date.now());
  let now = $state(Date.now());
  $effect.pre(() => {
    void anchorKey;
    since = now = Date.now();
  });
  $effect(() => {
    if (!running) return;
    const sync = () => {
      if (document.visibilityState === "visible") now = Date.now();
    };
    sync();
    const tick = setInterval(sync, 1000);
    document.addEventListener("visibilitychange", sync);
    return () => {
      clearInterval(tick);
      document.removeEventListener("visibilitychange", sync);
    };
  });
  const elapsed = $derived(goal ? liveElapsed(goal.elapsed_ms, running, since, now) : 0);
  let busy = $state<"stop" | "resume" | null>(null);

  async function act(what: "stop" | "resume") {
    if (busy) return;
    busy = what;
    try {
      if (what === "stop") await conversations.stopGoal(id);
      else await conversations.resumeGoal(id);
    } catch (e) {
      showError(e);
    } finally {
      busy = null;
    }
  }

  const stateText = $derived.by(() => {
    if (mode === "run" || mode === "ask" || mode === "work") return t(`goal_state_${mode}`);
    return mode ? `${t("goal_state_paused")} · ${t(`goal_why_${mode}`)}` : "";
  });
  const chipText = $derived.by(() => {
    if (mode === "run" || mode === "ask" || mode === "work") return t(`goal_state_${mode}`);
    return mode ? t(`goal_chip_${mode}`) : "";
  });
  /** Spent and time, as far as limits were set. */
  const limits = $derived.by(() => {
    if (!goal) return [];
    const out: string[] = [];
    if (goal.cap_microusd !== undefined) {
      out.push(`${money(goal.spent_microusd)} / ${capText(goal.cap_microusd / 1_000_000)}`);
    }
    if (goal.max_minutes !== undefined) {
      out.push(`${elapsedText(elapsed)} / ${minutesText(goal.max_minutes)}`);
    }
    return out;
  });
  const lights = $derived(goal ? level(goal) : undefined);
  const note = $derived(
    mode && mode !== "run" ? t(`goal_note_${mode}`, { bot, n: (goal?.turn ?? 0) + 1 }) : "",
  );
  /** What the bot waits for, in the words of the reviewer: plain text. */
  const review = $derived(mode === "waiting" ? (goal?.note?.trim() ?? "") : "");
</script>

{#if goal && mode}
  <BarFrame class={paused ? "gb paused" : "gb"} {open} role="region" aria-label={t("goal_bar")} data-goal={mode}>
    {#snippet panel()}
        <div class="body">
          <p class="full"><small>{t("goal_full")}</small>{visible(goal.objective)}</p>
          <div class="row">
            <span class="m">{t("goal_turn", { n: goal.turn, max: goal.max_turns })}</span>
            <span class="m"><Icon name="tool-recall" />{elapsedText(elapsed)}{goal.max_minutes !== undefined ? ` / ${minutesText(goal.max_minutes)}` : ""}</span>
            <span class="chip" class:run={mode === "run"} class:pause={paused}>
              {#if mode === "run"}<BusyBars label={t("goal_state_run")} />{:else}{chipText}{/if}
            </span>
          </div>
          {#if goal.cap_microusd !== undefined}
            <div class="gauge">
              <DiodeGauge level={lights} label={t("goal_spent")} />
              <span class="lbl"><b>{money(goal.spent_microusd)}</b> / {capText(goal.cap_microusd / 1_000_000)}</span>
            </div>
          {/if}
          {#if review}<p class="note review" data-goal-note>{visible(review)}</p>{/if}
          {#if note}<p class="note">{note}</p>{/if}
          {#if goal.cost_partial}<p class="note cost">{t("goal_note_partial")}</p>{/if}
        </div>
        <div class="acts">
          <Button small busy={busy === "stop"} disabled={busy !== null} aria-label={t("goal_stop_label")} onclick={() => act("stop")}>
            <Icon name="stop" />{t("goal_stop")}
          </Button>
        </div>
    {/snippet}
    <button type="button" class="pill line" aria-expanded={open} onclick={toggle}>
      <span class="gi"><Icon name="tool-job" /></span>
      <span class="lab">{t("goal_bar")}</span>
      <span class="sep">·</span>
      <span class="txt">
        {t("goal_turn", { n: goal.turn, max: goal.max_turns })}{#if mode !== "run"}<span class="sep"> · </span><span class="st">{stateText}</span>{/if}{#each limits as extra (extra)}<span class="sep"> · </span>{extra}{/each}
      </span>
      {#if mode === "run"}<BusyBars label={t("goal_state_run")} />{/if}
      <span class="up" class:open aria-hidden="true"><Icon name="down" /></span>
    </button>
    {#if paused}
      <span class="resume">
        <Button small variant="primary" busy={busy === "resume"} disabled={busy !== null} onclick={() => act("resume")}>
          {t("goal_resume")}
        </Button>
      </span>
    {/if}
  </BarFrame>
{/if}

<style>
  /* The frame, the height and the hover of the line are BarFrame's. */
  .resume {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    padding-right: var(--space-1);
  }
  .pill {
    border: 0;
    background: none;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }
  .pill:focus-visible {
    outline: 2px solid var(--accent-focus);
    outline-offset: -2px;
    border-radius: var(--radius-bar);
  }
  .gi {
    display: flex;
    flex-shrink: 0;
    color: var(--accent-text);
  }
  .lab {
    flex-shrink: 0;
    color: var(--text-1);
    font-weight: 600;
    white-space: nowrap;
  }
  .sep {
    flex-shrink: 0;
    color: var(--text-3);
  }
  .txt {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .st {
    color: var(--accent-text);
    font-weight: 600;
  }
  :global(.paused) .gi,
  :global(.paused) .st {
    color: var(--text-2);
  }
  /* The panel opens above the line: folded, the arrow points up; open, down. */
  .up {
    display: flex;
    flex-shrink: 0;
    color: var(--text-2);
    transform: rotate(180deg);
    transition: transform var(--dur-fast) ease;
  }
  .up.open {
    transform: none;
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 12px 12px 4px;
  }
  .full {
    font-size: var(--text-md);
    font-weight: 550;
    line-height: 1.45;
    overflow-wrap: anywhere;
    max-height: 30dvh;
    overflow-y: auto;
  }
  .full small {
    display: block;
    margin-bottom: 2px;
    color: var(--text-3);
    font-size: var(--text-xs);
    font-weight: 600;
    letter-spacing: 0.03em;
    text-transform: uppercase;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px 12px;
    min-width: 0;
    color: var(--text-2);
  }
  .m {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    white-space: nowrap;
    font-variant-numeric: tabular-nums;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-height: 24px;
    padding: 0 var(--space-3);
    border-radius: var(--radius-pill);
    background: var(--accent-soft);
    color: var(--accent-text);
    font-weight: 550;
    white-space: nowrap;
  }
  .chip.pause {
    background: var(--surface-3);
    color: var(--text-1);
  }
  .gauge {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .lbl {
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .lbl b {
    color: var(--text-1);
    font-weight: 600;
  }
  .note {
    color: var(--text-2);
    line-height: 1.45;
  }
  .note.review {
    max-height: 30dvh;
    overflow-y: auto;
    color: var(--text-1);
    overflow-wrap: anywhere;
  }
  .note.cost {
    color: var(--text-3);
  }
  .acts {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    padding: 4px 12px 8px;
  }
  @container bar (max-width: 520px) {
    .acts :global(.key) {
      flex: 1;
      min-height: 44px;
      font-size: var(--text-md);
    }
    .acts {
      padding-top: 8px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .up {
      transition: none;
    }
  }
</style>
