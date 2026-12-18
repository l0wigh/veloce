<script lang="ts">
  import { prefs, client, session } from "../../lib/stores";
  import type { Spending } from "../../lib/rpc/methods";
  import {
    Button, Card, errorText, Input, Notice, Section, showError, Spinner, toasts,
  } from "../../lib/ui";
  import { money, parseAmount, parseSteps } from "./helpers";
  import { t } from "./messages";

  let spending = $state.raw<Spending | null>(null);
  let failed = $state("");
  let turn = $state("");
  let day = $state("");
  let steps = $state("");
  let saving = $state(false);

  const turnAmount = $derived(parseAmount(turn));
  const dayAmount = $derived(parseAmount(day));
  const stepCount = $derived(parseSteps(steps));

  function show(result: Spending) {
    spending = result;
    turn = result.turn_usd === null ? "" : String(result.turn_usd);
    day = result.day_usd === null ? "" : String(result.day_usd);
    steps = String(result.max_steps);
  }

  async function load() {
    failed = "";
    try {
      show(await client.call("spending.get", {}));
    } catch (e) {
      failed = errorText(e);
    }
  }
  $effect(() => {
    if (session.can("spending.get")) void load();
  });

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (turnAmount === undefined || dayAmount === undefined || stepCount === undefined) return;
    saving = true;
    try {
      const limits = { turn_usd: turnAmount, day_usd: dayAmount, max_steps: stepCount };
      show(await client.call("spending.set", limits));
      toasts.show(t("limits_saved"), "ok");
    } catch (e) {
      showError(e);
    } finally {
      saving = false;
    }
  }
</script>

{#if session.can("spending.get")}
  <Section title={t("limits")}>
    {#if failed}
      <Notice tone="danger" role="alert">
        {failed}
        {#snippet action()}<Button small onclick={load}>{t("retry")}</Button>{/snippet}
      </Notice>
    {:else if !spending}
      <Spinner />
    {:else}
      <Card>
        <form class="stack" onsubmit={save}>
          {#if spending.error}
            <Notice tone="danger" role="alert">{spending.error}</Notice>
          {/if}
          <Input
            label={t("limit_turn")}
            inputmode="decimal"
            autocomplete="off"
            bind:value={turn}
            hint={t("limit_turn_help")}
            error={turnAmount === undefined ? t("limit_invalid") : undefined}
          />
          <Input
            label={t("limit_day")}
            inputmode="decimal"
            autocomplete="off"
            bind:value={day}
            hint={t("limit_day_help", { zone: spending.timezone })}
            error={dayAmount === undefined ? t("limit_invalid") : undefined}
          />
          <p>
            {t("spent_today", {
              date: spending.date,
              amount: money(spending.today_usd, prefs.locale),
            })}
          </p>
          <p class="muted">{t("limit_values")}</p>
          <p class="muted"><strong>{t("limit_not_covered")}</strong></p>
          {#if spending.uncovered.length}
            <p class="muted">{t("limit_bots", { bots: spending.uncovered.join(", ") })}</p>
          {/if}
          <p class="muted">{t("limit_how")}</p>
          <p class="muted">{t("limit_unpriced")}</p>
          <Input
            label={t("limit_steps")}
            inputmode="numeric"
            autocomplete="off"
            bind:value={steps}
            hint={t("limit_steps_help")}
            error={stepCount === undefined ? t("limit_steps_invalid") : undefined}
          />
          <div>
            <Button
              type="submit"
              variant="primary"
              busy={saving}
              disabled={turnAmount === undefined ||
                dayAmount === undefined ||
                stepCount === undefined}
            >
              {t("limits_save")}
            </Button>
          </div>
        </form>
      </Card>
    {/if}
  </Section>
{/if}

<style>
</style>
