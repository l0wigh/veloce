<script lang="ts">
  import type { GoalState } from "../../lib/proto/GoalState";
  import { conversations } from "../../lib/stores";
  import { Button, Card, Chip, Icon, Markdown, PixelIcon, showError } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import Confetti from "./Confetti.svelte";
  import { capped, elapsedText, failed, money, capText, DEFAULT_TURNS, resumable, subscription } from "./goals";
  import { t } from "./messages";

  /**
   * The end of a goal, in the thread: "Reported" (the report, to confirm or to
   * continue), "Stopped" (why, to resume), or, once confirmed, one folded line.
   * `running`: a turn is under way, nothing can be decided.
   */
  let {
    id,
    bot,
    goal,
    running,
  }: {
    id: number;
    bot: string;
    goal: GoalState;
    running: boolean;
  } = $props();

  let busy = $state<"confirm" | "resume" | null>(null);
  /** Confetti, once, when the human confirms the goal with the button. */
  let cheer = $state(false);
  async function act(what: "confirm" | "resume") {
    if (busy || running) return;
    busy = what;
    try {
      if (what === "confirm") {
        await conversations.closeGoal(id);
        cheer = true;
      } else await conversations.resumeGoal(id);
    } catch (e) {
      showError(e);
    } finally {
      busy = null;
    }
  }

  const KNOWN = ["turns", "time", "cap", "errors", "no_progress", "stop"] as const;
  const known = $derived(KNOWN.find((r) => r === goal.reason));
  const title = $derived(known ? t(`goal_stop_${known}` as "goal_stop_turns") : t("goal_stop_other"));
  const why = $derived(
    known
      ? t(`goal_why_${known}` as "goal_why_turns", { n: goal.turn, max: goal.max_turns })
      : t("goal_why_other"),
  );
  /** What "Resume" adds, or why there is no such key. */
  const tip = $derived(
    goal.reason === "cap" || capped(goal)
      ? t("goal_resume_cap")
      : goal.reason === "turns"
        ? t("goal_resume_turns", { n: DEFAULT_TURNS })
        : goal.reason === "time"
          ? t("goal_resume_time")
          : "",
  );
  const note = $derived(goal.note?.trim());
  const bad = $derived(failed(goal.reason));
  const cost = $derived(subscription(goal) ? t("goal_cost_subscription") : money(goal.spent_microusd));
</script>

{#snippet stats()}
  <dl class="stats">
    <div class="stat"><dt>{t("goal_stat_turns")}</dt><dd>{goal.turn} / {goal.max_turns}</dd></div>
    <div class="stat">
      <dt>{t("goal_stat_cost")}</dt>
      <dd>
        {cost}{#if goal.cap_microusd !== undefined && !subscription(goal)}
          <small> / {capText(goal.cap_microusd / 1_000_000)}</small>{/if}
      </dd>
    </div>
    <div class="stat"><dt>{t("goal_stat_time")}</dt><dd>{elapsedText(goal.elapsed_ms)}</dd></div>
  </dl>
  {#if goal.cost_partial}<p class="partial">{t("goal_cost_partial")}</p>{/if}
{/snippet}

<!-- The words of a model: plain text, never Markdown. -->
{#snippet review()}
  {#if note}<p class="review" data-goal-note><b>{t("goal_review")}</b><span>{visible(note)}</span></p>{/if}
{/snippet}

{#snippet resume(label: string)}
  <Button busy={busy === "resume"} disabled={running || busy !== null} onclick={() => act("resume")}>
    <PixelIcon name="play" />{label}
  </Button>
{/snippet}

<div class="wrap">
{#if cheer}<Confetti ondone={() => (cheer = false)} />{/if}
{#if goal.phase === "done"}
  <div class="folded" data-goal-card="done">
    <span class="tick"><PixelIcon name="check" /></span>
    <b>{t("goal_card_done")}</b>
    <span class="rest">· {t("goal_turns_value", { n: goal.turn })} · {cost} · {elapsedText(goal.elapsed_ms)}</span>
  </div>
{:else if goal.phase === "reported"}
  <section class="end reported" data-goal-card="reported">
    <Card>
      <div class="inner">
        <div class="top">
          <Chip tone="ok"><Icon name="flag" size={13} />{t("goal_card_reported")}</Chip>
          <span class="title">{goal.report ? t("goal_reported_title", { bot }) : t("goal_reviewed_title")}</span>
        </div>
        <p class="goal"><b>{t("goal_objective")}</b><span>{visible(goal.objective)}</span></p>
        <!-- The report of a plan is in the plan's own card. -->
        {#if goal.report && !goal.from_plan}
          <div class="report"><Markdown source={goal.report} copy /></div>
        {/if}
        {@render review()}
        {@render stats()}
        <div class="foot">
          <span class="tip">{capped(goal) ? t("goal_resume_cap") : t("goal_reported_tip")}</span>
          <div class="keys">
            {#if !capped(goal)}{@render resume(t("goal_continue"))}{/if}
            <Button
              variant="primary"
              busy={busy === "confirm"}
              disabled={running || busy !== null}
              onclick={() => act("confirm")}
            >
              <PixelIcon name="check" />{t("goal_confirm")}
            </Button>
          </div>
        </div>
      </div>
    </Card>
  </section>
{:else if goal.phase === "stopped"}
  <section class="end stopped" class:bad data-goal-card="stopped">
    <Card>
      <div class="inner">
        <div class="top">
          <Chip tone={bad ? "danger" : "neutral"}><Icon name="stop" size={11} />{t("goal_card_stopped")}</Chip>
          <span class="title">{title}</span>
        </div>
        <p class="goal"><b>{t("goal_objective")}</b><span>{visible(goal.objective)}</span></p>
        <p class="why" class:bad>
          {#if bad}<Icon name="alert" size={15} />{/if}
          <span>{why}</span>
        </p>
        {@render review()}
        {@render stats()}
        {#if tip || resumable(goal)}
          <div class="foot">
            <span class="tip">{tip}</span>
            {#if resumable(goal)}<div class="keys">{@render resume(t("goal_resume"))}</div>{/if}
          </div>
        {/if}
      </div>
    </Card>
  </section>
{/if}
</div>

<style>
  .wrap {
    position: relative;
    min-width: 0;
  }
  .tick {
    display: inline-flex;
  }
  .end {
    container: ec / inline-size;
    min-width: 0;
  }
  .reported :global(.card) {
    border-color: var(--accent-border);
  }
  .bad :global(.card) {
    border-color: color-mix(in srgb, var(--danger) 35%, transparent);
  }
  .inner {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
  }
  .top {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .top :global(.chip) {
    gap: 5px;
  }
  .title {
    font-size: var(--text-md);
    font-weight: 600;
    line-height: 1.4;
  }
  .goal {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    min-width: 0;
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .goal b {
    flex-shrink: 0;
    color: var(--text-3);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .goal span {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .report {
    padding: var(--space-3);
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    overflow-wrap: anywhere;
  }
  .review {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    font-size: var(--text-sm);
    line-height: 1.5;
  }
  .review b {
    color: var(--text-3);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .review span {
    overflow-wrap: anywhere;
  }
  .why {
    display: flex;
    align-items: flex-start;
    gap: var(--space-2);
    color: var(--text-2);
    font-size: var(--text-sm);
    line-height: 1.5;
  }
  .why.bad {
    color: var(--text-1);
  }
  .why.bad :global(svg) {
    color: var(--danger);
    margin-top: 2px;
  }
  .stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 1px;
    margin: 0;
    overflow: hidden;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--line);
  }
  .stat {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
    padding: 8px 12px;
    background: var(--surface-2);
  }
  .stat dt {
    color: var(--text-3);
    font-size: var(--text-2xs);
    font-weight: 600;
    letter-spacing: 0.03em;
    text-transform: uppercase;
  }
  .stat dd {
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-md);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .stat small {
    color: var(--text-3);
    font-size: var(--text-xs);
    font-weight: 400;
  }
  .partial {
    color: var(--text-3);
    font-size: var(--text-xs);
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--space-3);
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .tip:empty {
    display: none;
  }
  .foot .keys {
    margin-left: auto;
  }
  .tip {
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .folded {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    padding: 9px 12px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-1);
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .folded :global(svg) {
    color: var(--accent-text);
  }
  .folded b {
    color: var(--text-1);
    font-weight: 600;
  }
  .rest {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  @container ec (max-width: 479px) {
    .foot {
      flex-direction: column;
      align-items: stretch;
    }
    .foot .keys {
      margin-left: 0;
    }
    .foot :global(.key) {
      flex: 1 1 auto;
      min-height: 44px;
      font-size: var(--text-md);
    }
    .stat {
      padding: 8px 10px;
    }
  }
</style>
