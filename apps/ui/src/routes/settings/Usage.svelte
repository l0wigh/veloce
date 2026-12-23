<script lang="ts">
  import { prefs, client, session } from "../../lib/stores";
  import {
    Button, Card, errorText, Notice, Page, Select, Spinner,
  } from "../../lib/ui";
  import type { UsageSummary, UsageTotals } from "../../lib/rpc/methods";
  import { count, money, usageGroupLabel, type UsageGroupBy } from "./helpers";
  import { t } from "./messages";

  const PERIODS = ["7d", "30d", "90d", "365d"] as const;
  const GROUPS: UsageGroupBy[] = [
    "bot_model", "bot", "model", "provider", "room", "conv", "caller", "day",
  ];

  let period = $state<(typeof PERIODS)[number]>("30d");
  let by = $state<UsageGroupBy>("bot_model");
  let summary = $state.raw<UsageSummary | null>(null);
  let failed = $state("");
  let asked = 0;

  const periods = $derived(PERIODS.map((p) => ({ value: p, label: t(`period_${p}`) })));
  const groups = $derived(GROUPS.map((g) => ({ value: g, label: t(`group_${g}`) })));

  async function load(since: string, group: UsageGroupBy) {
    const request = ++asked;
    summary = null;
    failed = "";
    try {
      const result = await client.call("usage.summary", {
        since,
        by: group === "bot_model" ? undefined : group,
      });
      if (request === asked) summary = result;
    } catch (e) {
      if (request === asked) failed = errorText(e);
    }
  }
  $effect(() => {
    if (session.can("usage.summary")) void load(period, by);
  });

  function cost(totals: UsageTotals): string {
    if (totals.cost_usd === null) return t("cost_unknown");
    const text = money(totals.cost_usd, prefs.locale);
    return totals.partial ? t("cost_partial", { cost: text }) : text;
  }
</script>

{#snippet figures(totals: UsageTotals)}
  <dl>
    <div>
      <dt>{t("cost")}</dt>
      <dd>{cost(totals)}</dd>
    </div>
    <div>
      <dt>{t("calls")}</dt>
      <dd>{count(totals.calls, prefs.locale)}</dd>
    </div>
    <div>
      <dt>{t("tokens_in")}</dt>
      <dd>{count(totals.input, prefs.locale)}</dd>
    </div>
    <div>
      <dt>{t("tokens_out")}</dt>
      <dd>{count(totals.output, prefs.locale)}</dd>
    </div>
  </dl>
{/snippet}

<Page title={t("usage")} back="/settings">
  {#if session.can("usage.summary")}
    <Select label={t("period")} options={periods} bind:value={period} />
    <Select label={t("group_by")} options={groups} bind:value={by} />
    {#if failed}
      <Notice tone="danger" role="alert">
        {failed}
        {#snippet action()}<Button small onclick={() => load(period, by)}>{t("retry")}</Button>{/snippet}
      </Notice>
    {:else if !summary}
      <Spinner />
    {:else if !summary.total.calls}
      <p class="muted">{t("no_usage")}</p>
    {:else}
      <Card>{@render figures(summary.total)}</Card>
      {#each summary.groups as group, i (i)}
        <Card>
          <p class="name"><strong>{usageGroupLabel(group, by, t("group_none"))}</strong></p>
          {@render figures(group)}
        </Card>
      {/each}
      {#if summary.total.partial || summary.total.cost_usd === null}
        <p class="muted">{t("partial_note")}</p>
      {/if}
      <p class="muted">{t("estimate")} {t("tokens_note")}</p>
    {/if}
  {:else if session.info}
    <p class="muted">{t("unsupported")}</p>
  {/if}
</Page>

<style>
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(var(--tile-xs), 1fr));
    gap: var(--space-3);
    margin: 0;
  }
  dt {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  dd {
    margin: 0;
    font-weight: 650;
  }
  .name {
    margin-bottom: var(--space-3);
    overflow-wrap: anywhere;
  }
</style>
