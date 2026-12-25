<script lang="ts">
  import { prefs, client, session } from "../../lib/stores";
  import {
    Button, Card, errorText, Notice, Select, Spinner,
  } from "../../lib/ui";
  import type { UsageSummary, UsageTotals } from "../../lib/rpc/methods";
  import { dailyCosts, type Day } from "./daily";
  import DailyCost from "./DailyCost.svelte";
  import { count, money, usageGroupLabel, type UsageGroupBy } from "./helpers";
  import SettingsPage from "./SettingsPage.svelte";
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
  /** The cost of each day of the period, whatever the grouping below. */
  let days = $state.raw<Day[] | null>(null);
  let daysFailed = $state("");
  let daysAsked = 0;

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

  async function loadDays(since: string) {
    const request = ++daysAsked;
    days = null;
    daysFailed = "";
    try {
      const result = await client.call("usage.summary", { since, by: "day" });
      if (request === daysAsked) days = dailyCosts(result, Date.now() / 1000);
    } catch (e) {
      if (request === daysAsked) daysFailed = errorText(e);
    }
  }
  $effect(() => {
    if (session.can("usage.summary")) void loadDays(period);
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

<SettingsPage title={t("usage")}>
  {#if session.can("usage.summary")}
    <div class="choices">
      <Select label={t("period")} options={periods} bind:value={period} />
      <Select label={t("group_by")} options={groups} bind:value={by} />
    </div>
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
      <Card>
        <div class="total">
          {#if days}
            <DailyCost {days} />
          {:else if daysFailed}
            <Notice tone="danger" role="alert">
              {daysFailed}
              {#snippet action()}<Button small onclick={() => loadDays(period)}>{t("retry")}</Button>{/snippet}
            </Notice>
          {:else}
            <Spinner />
          {/if}
          {@render figures(summary.total)}
        </div>
      </Card>
      <ul class="groups">
        {#each summary.groups as group, i (i)}
          <li>
            <p class="name"><strong>{usageGroupLabel(group, by, t("group_none"))}</strong></p>
            {@render figures(group)}
          </li>
        {/each}
      </ul>
      {#if summary.total.partial || summary.total.cost_usd === null}
        <p class="muted">{t("partial_note")}</p>
      {/if}
      <p class="muted">{t("estimate")} {t("tokens_note")}</p>
    {/if}
  {:else if session.info}
    <p class="muted">{t("unsupported")}</p>
  {/if}
</SettingsPage>

<style>
  .choices {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 200px), 1fr));
    gap: var(--space-3);
  }
  .choices :global(select) {
    width: 100%;
    min-width: 0;
  }
  .total {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  .total > dl {
    padding-top: var(--space-4);
    border-top: 1px solid var(--border);
  }
  .groups {
    margin: 0;
    padding: 0;
    border-top: 1px solid var(--border);
    list-style: none;
  }
  .groups li {
    padding: var(--space-3) 0;
    border-bottom: 1px solid var(--border);
  }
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
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }
  .name {
    margin-bottom: var(--space-2);
    overflow-wrap: anywhere;
  }
</style>
