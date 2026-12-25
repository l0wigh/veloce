<script lang="ts">
  import { chats, conversations, session } from "../../../lib/stores";
  import type { Item } from "../../../lib/stores/transcript";
  import { Button, CopyButton, Icon, Markdown, showError } from "../../../lib/ui";
  import { visible } from "../../permissions/visible";
  import { confirmsPlan, goalFree } from "../goals";
  import GoalWindow from "../GoalWindow.svelte";
  import { cards, type Card } from "../plans";
  import Choice from "./Choice.svelte";
  import { t } from "./messages";

  /** The last plan, or the version asked for, with the same decisions as its card in the thread. */
  let { id, items, target, onpick }: { id: number; items: Item[]; target?: string; onpick: (callId: string) => void } =
    $props();

  type Plan = Card & { kind: "plan" };
  const conversation = $derived(chats.views[id]?.conversation);
  const running = $derived(chats.views[id]?.running ?? false);
  const all = $derived([...cards(items, conversation?.plan_state, confirmsPlan(conversation?.goal_state)).values()]);
  const plans = $derived(all.filter((c): c is Plan => c.kind === "plan"));
  const plan = $derived(plans.find((p) => p.callId === target) ?? plans[plans.length - 1]);
  const versions = $derived(plans.filter((p) => p.path === plan.path));
  /** What the bot reported on the last plan: nothing was presented since. */
  const report = $derived.by(() => {
    const last = all.findLast((c) => c.kind === "report");
    if (last?.kind !== "report" || plan !== plans[plans.length - 1]) return null;
    const order = items.flatMap((i) => (i.kind === "turn" ? i.blocks : [])).filter((b) => b.kind === "tool");
    const place = (callId: string) => order.findLastIndex((b) => b.callId === callId);
    return place(last.callId) > place(plan.callId) ? last : null;
  });
  const title = $derived(visible(plan.title) || t("plan"));
  const canGoal = $derived(session.can("goal.start") && goalFree(conversations.get(id)?.goal_state));

  let goalWindow = $state(false);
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
</script>

<div class="tab">
  <div class="line">
    <strong>{title}</strong>
    {#if versions.length > 1}
      <Choice
        label={t("version")}
        value={plan.callId}
        options={versions.map((p) => ({ value: p.callId, label: t("version_n", { n: p.version }) }))}
        onchoose={onpick}
      />
    {:else}
      <span class="muted">{t("version_n", { n: plan.version })}</span>
    {/if}
    {#if plan.standing.kind === "replaced"}
      <span class="badge old">{t("plan_replaced", { n: plan.standing.by })}</span>
    {:else if plan.standing.kind !== "plain"}
      <span class="badge" class:done={plan.standing.kind === "done"}>{t(`plan_${plan.standing.kind}`)}</span>
    {/if}
  </div>
  <code>{visible(plan.path, true)}</code>
  <Markdown source={plan.text} copy />
  <div class="keys">
    {#if plan.standing.kind === "proposed"}
      <Button
        small
        variant="primary"
        {busy}
        disabled={running}
        onclick={() => decide(() => conversations.approvePlan(id, plan.version))}
      >
        {t("plan_approve")}
      </Button>
      {#if canGoal}
        <Button small disabled={running} onclick={() => (goalWindow = true)}>
          <Icon name="goal" />{t("plan_approve_goal")}
        </Button>
      {/if}
    {/if}
    <CopyButton text={plan.text} />
  </div>
  {#if report}
    <section>
      <h3>{t("plan_report")}</h3>
      <Markdown source={report.text} copy />
      {#if report.closable}
        <div class="keys">
          <Button small variant="primary" {busy} disabled={running} onclick={() => decide(() => conversations.finishPlan(id))}>
            {t("plan_finish")}
          </Button>
        </div>
      {/if}
    </section>
  {/if}
</div>

{#if goalWindow}
  <GoalWindow
    {id}
    objective={t("plan_objective", { title })}
    planVersion={plan.version}
    onclose={() => (goalWindow = false)}
    onstarted={() => (goalWindow = false)}
  />
{/if}

<style>
  .tab,
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
  }
  .tab {
    padding: var(--space-4);
    font-size: var(--text-sm);
  }
  section {
    padding-top: var(--space-3);
    border-top: 1px solid var(--border);
  }
  .line,
  .keys {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  strong {
    min-width: 0;
    font-size: var(--text-md);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  h3 {
    margin: 0;
    font-size: var(--text-sm);
  }
  code {
    color: var(--text-2);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }
  .badge {
    padding: 2px 7px;
    border: 1px solid var(--plan-border);
    border-radius: var(--radius-xs);
    background: var(--plan-soft);
    color: var(--plan-text);
    font-size: var(--text-xs);
    font-weight: 500;
  }
  .badge.done {
    border-color: var(--success-border);
    background: var(--success-soft);
    color: var(--success-text);
  }
  .badge.old {
    border-color: var(--border);
    background: var(--surface);
    color: var(--text-2);
  }
</style>
