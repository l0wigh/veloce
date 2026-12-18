<script lang="ts">
  import { conversations } from "../../lib/stores";
  import { Button, Card, Chip, Markdown, showError } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import Disclosure from "./Disclosure.svelte";
  import MessageActions from "./MessageActions.svelte";
  import { t } from "./messages";
  import type { Card as PlanCardData } from "./plans";

  /**
   * A plan or a report of the bot, in the thread in place of its call. The
   * text goes through `Markdown` (sanitized), the keys sit below the card.
   * `running`: a turn is under way, nothing can be decided.
   */
  let { card, id, running }: { card: PlanCardData; id: number; running: boolean } = $props();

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
      {:else if card.kind === "report" && card.closable}
        <Button small variant="primary" {busy} disabled={running} onclick={() => decide(() => conversations.finishPlan(id))}>
          {t("plan_finish")}
        </Button>
      {/if}
      <MessageActions text={card.text} />
    </div>
  </section>
{/if}

<style>
  .plan {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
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
  .keys {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }
</style>
