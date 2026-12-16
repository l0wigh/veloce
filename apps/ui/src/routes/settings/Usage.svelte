<script lang="ts">
  import { prefs, client, session } from "../../lib/stores";
  import { Button, Card, errorText, Select, Spinner } from "../../lib/ui";
  import type { UsageSummary, UsageTotals } from "../../lib/rpc/methods";
  import { count, money } from "./helpers";
  import { t } from "./messages";

  const PERIODS = ["7d", "30d", "90d", "365d"] as const;

  let period = $state<(typeof PERIODS)[number]>("30d");
  let summary = $state.raw<UsageSummary | null>(null);
  let failed = $state("");
  let asked = 0;

  const periods = $derived(PERIODS.map((p) => ({ value: p, label: t(`period_${p}`) })));

  async function load(since: string) {
    const request = ++asked;
    summary = null;
    failed = "";
    try {
      const result = await client.call("usage.summary", { since });
      if (request === asked) summary = result;
    } catch (e) {
      if (request === asked) failed = errorText(e);
    }
  }
  $effect(() => {
    if (session.can("usage.summary")) void load(period);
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

{#if session.can("usage.summary")}
  <section class="stack">
    <h2>{t("usage")}</h2>
    <Select label={t("period")} options={periods} bind:value={period} />
    {#if failed}
      <p class="error" role="alert">{failed}</p>
      <div><Button onclick={() => load(period)}>{t("retry")}</Button></div>
    {:else if !summary}
      <Spinner />
    {:else if !summary.total.calls}
      <p class="muted">{t("no_usage")}</p>
    {:else}
      <Card>{@render figures(summary.total)}</Card>
      {#each summary.groups as group, i (i)}
        <Card>
          <p class="name"><strong>{group.bot}</strong> <span class="muted mono">{group.model}</span></p>
          {@render figures(group)}
        </Card>
      {/each}
      {#if summary.total.partial || summary.total.cost_usd === null}
        <p class="muted">{t("partial_note")}</p>
      {/if}
      <p class="muted">{t("estimate")} {t("tokens_note")}</p>
    {/if}
  </section>
{/if}

<style>
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(110px, 1fr));
    gap: var(--v-space-3);
    margin: 0;
  }
  dt {
    color: var(--v-muted);
    font-size: var(--v-text-xs);
  }
  dd {
    margin: 0;
    font-weight: 650;
  }
  .name {
    margin-bottom: var(--v-space-3);
    overflow-wrap: anywhere;
  }
  .error {
    color: var(--v-danger);
  }
</style>
