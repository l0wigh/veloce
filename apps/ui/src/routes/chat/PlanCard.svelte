<script lang="ts">
  import { conversations, session } from "../../lib/stores";
  import { Button, Card, Chip, Markdown, Icon, showError } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import Disclosure from "./Disclosure.svelte";
  import GoalWindow from "./GoalWindow.svelte";
  import { goalFree } from "./goals";
  import MessageActions from "./MessageActions.svelte";
  import { t } from "./messages";
  import { sideLink } from "./sideLink";
  import type { Card as PlanCardData } from "./plans";

  /**
   * A plan or a report of the bot, in the thread in place of its call. The
   * text goes through `Markdown` (sanitized), the keys sit below the card.
   * `running`: a turn is under way, nothing can be decided.
   */
  let { card, id, running, callId }: { card: PlanCardData; id: number; running: boolean; callId: string } =
    $props();
  const side = sideLink();

  let busy = $state(false);
  async function decide(call: () => Promise<void>) {
    busy = true;
    try {
      await call();
    } catch (e) {
      showError(e);
    } finally {
      busy = false;
    }
  }

  /** "Approve as goal": only where the server has goals, and none is under way. */
  const canGoal = $derived(session.can("goal.start") && goalFree(conversations.get(id)?.goal_state));
  let goalWindow = $state(false);

  const standing = $derived(card.kind === "plan" ? card.standing : null);
  const title = $derived(card.kind === "plan" ? visible(card.title) || t("plan_card") : t("plan_report"));
</script>

{#snippet head()}
  <header>
    <div class="line">
      <strong class="title">{title}</strong>
      {#if card.kind === "plan"}
        <span class="version">{t("plan_version", { n: card.version })}</span>
        {#if standing?.kind === "approved"}
          <Chip>{t("plan_approved")}</Chip>
        {:else if standing?.kind === "done"}
          <Chip tone="ok">{t("plan_finished")}</Chip>
        {/if}
      {/if}
    </div>
    {#if card.kind === "plan"}<code class="path">{visible(card.path)}</code>{/if}
  </header>
{/snippet}

{#if card.kind === "plan" && standing?.kind === "replaced"}
  <Disclosure>
    {#snippet summary()}
      <span class="folded"><strong>{title}</strong> <span class="version">{t("plan_version", { n: card.version })}</span></span>
    {/snippet}
    {#snippet aside()}
      <span class="version">{t("plan_replaced", { n: standing.by })}</span>
    {/snippet}
    <div class="inner">
      {@render head()}
      <Markdown source={card.text} copy />
    </div>
  </Disclosure>
{:else}
  <section class="plan" data-plan={card.kind}>
    <Card>
      <div class="inner">
        {@render head()}
        <Markdown source={card.text} copy />
      </div>
    </Card>
    <div class="keys">
      {#if standing?.kind === "proposed" && card.kind === "plan"}
        <Button
          small
          variant="primary"
          {busy}
          disabled={running}
          onclick={() => decide(() => conversations.approvePlan(id, card.version))}
        >
          {t("plan_approve")}
        </Button>
        {#if canGoal}
          <Button small disabled={running} onclick={() => (goalWindow = true)}>
            <span class="goal"><Icon name="goal" /></span>{t("plan_approve_goal")}
          </Button>
        {/if}
      {:else if card.kind === "report" && card.closable}
        <Button small variant="primary" {busy} disabled={running} onclick={() => decide(() => conversations.finishPlan(id))}>
          {t("plan_finish")}
        </Button>
      {/if}
      {#if side && card.kind === "plan"}
        <Button small onclick={() => side("plan", callId)}><Icon name="panel" />{t("side_open")}</Button>
      {/if}
      <MessageActions text={card.text} />
    </div>
  </section>
{/if}

{#if goalWindow && card.kind === "plan"}
  <GoalWindow
    {id}
    objective={t("goal_plan_objective", { title: visible(card.title) || t("plan_card") })}
    planVersion={card.version}
    onclose={() => (goalWindow = false)}
    onstarted={() => (goalWindow = false)}
  />
{/if}

<style>
  .plan {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
  }
  .plan[data-plan="plan"] > :global(.card) {
    border-color: var(--plan-border);
  }
  .inner {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
  }
  header {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .title {
    font-size: var(--text-ui);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .version {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .path {
    color: var(--text-3);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }
  .folded {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Emerald, as the goal everywhere: never amber. */
  .goal {
    display: inline-flex;
    color: var(--accent-text);
  }
  .keys {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
