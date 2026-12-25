<script lang="ts">
  import { prefs } from "../../lib/stores";
  import { type Day, dayText, peak } from "./daily";
  import { money } from "./helpers";
  import { t } from "./messages";

  // One bar per day. The drawing says nothing to a screen reader: the sentence
  // and the table below it hold the same figures.
  let { days }: { days: Day[] } = $props();

  const HEIGHT = 100;
  const top = $derived(peak(days));
  const known = $derived(days.reduce((sum, day) => sum + day.usd, 0));
  const partial = $derived(days.some((day) => day.partial));
  const height = (day: Day) => (top ? (day.usd / top.usd) * HEIGHT : 0);
  /** `at least` when some calls have no price; `unknown` when none has one. */
  function cost(usd: number, incomplete: boolean): string {
    if (incomplete && usd === 0) return t("cost_unknown");
    const text = money(usd, prefs.locale);
    return incomplete ? t("cost_partial", { cost: text }) : text;
  }
  const label = $derived(
    top
      ? t("chart_label", {
          total: cost(known, partial),
          day: dayText(top.day, prefs.locale),
          max: cost(top.usd, top.partial),
        })
      : t(partial ? "chart_unknown" : "chart_zero"),
  );
</script>

<figure>
  <figcaption>
    <span>{t("chart_title")}</span>
    {#if top}<span class="max">{t("chart_max", { cost: cost(top.usd, top.partial) })}</span>{/if}
  </figcaption>
  <svg viewBox="0 0 {days.length} {HEIGHT}" preserveAspectRatio="none" role="img" aria-label={label}>
    {#each days as day, i (day.day)}
      <g>
        <title>{dayText(day.day, prefs.locale)} · {cost(day.usd, day.partial)}</title>
        <!-- The whole column answers the pointer, not the bar alone. -->
        <rect class="slot" x={i} y="0" width="1" height={HEIGHT} />
        {#if day.usd > 0}
          <rect class="bar" class:partial={day.partial} x={i + 0.12} y={HEIGHT - height(day)} width="0.76" height={height(day)} />
        {:else if day.partial}
          <rect class="unknown" x={i + 0.12} y={HEIGHT - 4} width="0.76" height="4" />
        {/if}
      </g>
    {/each}
  </svg>
  {#if days.length > 1}
    <div class="ends" aria-hidden="true">
      <span>{dayText(days[0].day, prefs.locale)}</span>
      <span>{dayText(days[days.length - 1].day, prefs.locale)}</span>
    </div>
  {/if}
  {#if !top}<p class="note">{t(partial ? "chart_unknown" : "chart_zero")}</p>{/if}
  {#if partial}
    <p class="note legend"><i aria-hidden="true"></i>{t("chart_partial")}</p>
  {/if}
  <p class="note">{t("chart_note")}</p>
  <details>
    <summary>{t("chart_table")}</summary>
    <div class="table">
      <table>
        <thead>
          <tr><th scope="col">{t("chart_day")}</th><th scope="col">{t("cost")}</th></tr>
        </thead>
        <tbody>
          {#each days as day (day.day)}
            <tr><th scope="row">{dayText(day.day, prefs.locale)}</th><td>{cost(day.usd, day.partial)}</td></tr>
          {/each}
        </tbody>
      </table>
    </div>
  </details>
</figure>

<style>
  figure {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
    margin: 0;
  }
  figcaption,
  .ends {
    display: flex;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  figcaption {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .max,
  .ends,
  .note {
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 400;
    font-variant-numeric: tabular-nums;
  }
  svg {
    display: block;
    width: 100%;
    height: 110px;
    border-bottom: 1px solid var(--border-strong);
  }
  .slot {
    fill: transparent;
  }
  g:hover .slot {
    fill: var(--surface-hover);
  }
  .bar {
    fill: var(--accent);
  }
  .bar.partial {
    opacity: 0.5;
  }
  .unknown {
    fill: var(--text-3);
  }
  .legend {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }
  .legend i {
    flex: none;
    width: 10px;
    height: 10px;
    background: var(--accent);
    opacity: 0.5;
  }
  summary {
    display: flex;
    align-items: center;
    min-height: var(--touch-target);
    color: var(--accent-text);
    font-size: var(--text-sm);
    cursor: pointer;
  }
  .table {
    max-height: var(--list-max-height);
    overflow-y: auto;
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
  }
  th,
  td {
    padding: var(--space-1) 0;
    border-bottom: 1px solid var(--border);
    font-weight: 400;
    text-align: left;
  }
  thead th {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  td,
  th:last-child {
    text-align: right;
  }
</style>
