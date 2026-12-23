<script lang="ts">
  import { prefs, client, session } from "../../lib/stores";
  import type { Spending } from "../../lib/rpc/methods";
  import {
    Button, Card, errorText, Input, Notice, Page, showError, Spinner, toasts,
  } from "../../lib/ui";
  import { money, parseAmount, parseRoomCaps, parseSteps } from "./helpers";
  import { t } from "./messages";

  let spending = $state.raw<Spending | null>(null);
  let failed = $state("");
  let turn = $state("");
  let day = $state("");
  let steps = $state("");
  let rooms = $state<{ name: string; amount: string }[]>([]);
  let saving = $state(false);

  const turnAmount = $derived(parseAmount(turn));
  const dayAmount = $derived(parseAmount(day));
  const stepCount = $derived(parseSteps(steps));
  const roomCaps = $derived(parseRoomCaps(rooms));

  function show(result: Spending) {
    spending = result;
    turn = result.turn_usd === null ? "" : String(result.turn_usd);
    day = result.day_usd === null ? "" : String(result.day_usd);
    steps = String(result.max_steps);
    rooms = Object.entries(result.rooms_usd ?? {}).map(([name, usd]) => ({
      name,
      amount: String(usd),
    }));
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
    if (
      turnAmount === undefined ||
      dayAmount === undefined ||
      stepCount === undefined ||
      roomCaps === undefined
    ) {
      return;
    }
    saving = true;
    try {
      const limits = {
        turn_usd: turnAmount,
        day_usd: dayAmount,
        max_steps: stepCount,
        rooms_usd: roomCaps,
      };
      show(await client.call("spending.set", limits));
      toasts.show(t("limits_saved"), "ok");
    } catch (e) {
      showError(e);
    } finally {
      saving = false;
    }
  }
</script>

<Page title={t("limits")} back="/settings">
  {#if session.can("spending.get")}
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
            <p><strong>{t("limit_rooms")}</strong></p>
            <p class="muted">{t("limit_rooms_help")}</p>
            {#each rooms as room, i (i)}
              <div class="room">
                <Input
                  label={t("limit_room_name")}
                  autocomplete="off"
                  bind:value={room.name}
                />
                <Input
                  label={t("limit_room_amount")}
                  inputmode="decimal"
                  autocomplete="off"
                  bind:value={room.amount}
                />
                <Button small onclick={() => rooms.splice(i, 1)}>
                  {t("limit_room_remove")}
                </Button>
              </div>
            {/each}
            {#if roomCaps === undefined}
              <Notice tone="danger" role="alert">{t("limit_rooms_invalid")}</Notice>
            {/if}
            <div>
              <Button small onclick={() => rooms.push({ name: "", amount: "" })}>
                {t("limit_room_add")}
              </Button>
            </div>
          </div>
          <div>
            <Button
              type="submit"
              variant="primary"
              busy={saving}
              disabled={turnAmount === undefined ||
                dayAmount === undefined ||
                stepCount === undefined ||
                roomCaps === undefined}
            >
              {t("limits_save")}
            </Button>
          </div>
        </form>
      </Card>
    {/if}
  {:else if session.info}
    <p class="muted">{t("unsupported")}</p>
  {/if}
</Page>

<style>
  .room {
    display: grid;
    grid-template-columns: 1fr 1fr auto;
    gap: var(--space-3);
    align-items: end;
  }
</style>
