<script lang="ts">
  import type { CronJob } from "../../lib/proto/CronJob";
  import { bots, conversations, cronjobs, prefs } from "../../lib/stores";
  import { Button, Checkbox, errorText, Input, Modal, Notice, Select, toasts } from "../../lib/ui";
  import { t } from "./messages";
  import {
    changeEvery, dayName, EVERY, type Plan, readSchedule, WEEK, writeSchedule,
  } from "./schedule";

  // A new job, or the change of one: its bot and its name then stay.
  let {
    job,
    zone = "",
    onclose,
  }: {
    job?: CronJob;
    /** The time zone of the server, when it is known. */
    zone?: string;
    onclose: () => void;
  } = $props();

  // The form starts from the job as it was when it opened: the page behind
  // reads the jobs again while it is typed.
  // svelte-ignore state_referenced_locally
  const old = job;
  let bot = $state(old?.bot ?? bots.names[0] ?? "");
  let name = $state(old?.name ?? "");
  /** What is sent. Only a choice made here changes it: a job opened and saved keeps its own. */
  let schedule = $state(old?.schedule ?? "0 9 * * *");
  let plan = $state<Plan>(readSchedule(old?.schedule ?? "") ?? { every: "day", time: "09:00" });
  let advanced = $state(old ? readSchedule(old.schedule) === null : false);
  /** The plain choices cannot say what is typed: leaving the field would lose it. */
  const stuck = $derived(advanced && schedule.trim() !== "" && readSchedule(schedule) === null);
  let prompt = $state(old?.prompt ?? "");
  const shared = old && !old.title && !old.dedicated && old.conversation ? String(old.conversation) : "";
  /** The choice of a new conversation at each run: no id is negative. */
  const EACH = "-1";
  let conversation = $state(old?.title ? EACH : shared);
  let title = $state(old?.title ?? "");
  let overlap = $state(old?.on_overlap ?? "skip");
  let catchUp = $state(old?.catch_up ?? false);
  let busy = $state(false);
  let failed = $state("");

  const complete = $derived(
    bot !== "" && name.trim() !== "" && schedule.trim() !== "" && prompt.trim() !== "" &&
      (conversation !== EACH || title.trim() !== ""),
  );
  const places = $derived.by(() => {
    const list = conversations.list
      .filter((c) => c.bot === bot && !(old?.dedicated && c.id === old.conversation))
      .map((c) => ({ value: String(c.id), label: `${c.title || t("untitled")} (#${c.id})` }));
    // Not in the list: kept as it is.
    if (shared && !list.some((c) => c.value === shared)) {
      list.unshift({ value: shared, label: `#${shared}` });
    }
    return [
      { value: "", label: t("own_conversation") },
      { value: EACH, label: t("new_conversation") },
      ...list,
    ];
  });

  function choose(next: Plan) {
    plan = next;
    schedule = writeSchedule(next);
  }
  function showPlain() {
    if (advanced) return;
    const read = readSchedule(schedule);
    if (read) plan = read;
    else choose({ every: "day", time: "09:00" });
  }
  /** An emptied number field is no choice, not a zero. */
  const typed = (text: string) => (text.trim() ? Number(text) : NaN);
  const shown = (value: number) => (Number.isNaN(value) ? "" : value);

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!complete || busy) return;
    busy = true;
    failed = "";
    const change = {
      schedule: schedule.trim(),
      prompt: prompt.trim(),
      conversation: conversation === EACH ? undefined : conversation || undefined,
      title: conversation === EACH ? title.trim() : undefined,
      catch_up: catchUp,
      on_overlap: overlap,
    };
    try {
      if (old) await cronjobs.update(old.id, change);
      else await cronjobs.add({ bot, name: name.trim(), ...change });
      toasts.show(t(old ? "saved" : "added"), "ok");
      onclose();
    } catch (e) {
      // Shown here: a toast would be under the window.
      failed = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal title={old ? t("edit_title", { name: old.name }) : t("add_title")} {onclose}>
  <form class="stack" onsubmit={save}>
    {#if !old}
      <Select
        label={t("bot")}
        options={bots.names.map((b) => ({ value: b, label: b }))}
        bind:value={bot}
        onchange={() => (conversation = "")}
      />
      <Input label={t("name")} autocomplete="off" bind:value={name} />
    {/if}
    <fieldset>
      <legend>{t("when")}</legend>
      {#if advanced}
        <Input label={t("schedule")} autocomplete="off" mono hint={t("schedule_help")} bind:value={schedule} />
      {:else}
        <div class="plain">
          <Select
            label={t("every")}
            options={EVERY.map((value) => ({ value, label: t(`every_${value}`) }))}
            bind:value={() => plan.every, (every) => choose(changeEvery(plan, every))}
          />
          {#if plan.every === "hour"}
            <Input
              type="number"
              min="0"
              max="59"
              inputmode="numeric"
              label={t("minute")}
              value={shown(plan.minute)}
              oninput={(e) => choose({ every: "hour", minute: typed(e.currentTarget.value) })}
            />
          {:else}
            {@const timed = plan}
            {#if timed.every === "month"}
              <Input
                type="number"
                min="1"
                max="31"
                inputmode="numeric"
                label={t("day_of_month")}
                hint={timed.day > 28 ? t("day_skipped") : undefined}
                value={shown(timed.day)}
                oninput={(e) => choose({ ...timed, day: typed(e.currentTarget.value) })}
              />
            {/if}
            <Input
              type="time"
              label={t("time")}
              value={timed.time}
              oninput={(e) => choose({ ...timed, time: e.currentTarget.value.slice(0, 5) })}
            />
          {/if}
        </div>
        {#if plan.every === "week"}
          {@const week = plan}
          <div class="days" role="group" aria-label={t("days")}>
            {#each WEEK as day (day)}
              {@const on = week.days.includes(day)}
              <button
                type="button"
                aria-pressed={on}
                aria-label={dayName(day, prefs.locale)}
                onclick={() =>
                  choose({ ...week, days: on ? week.days.filter((d) => d !== day) : [...week.days, day] })}
              >
                {dayName(day, prefs.locale, "short")}
              </button>
            {/each}
          </div>
          {#if week.days.length === 0}<p class="bad" role="alert">{t("days_none")}</p>{/if}
        {/if}
      {/if}
      <p class="note">{zone ? t("zone_now", { zone }) : t("zone")}</p>
      <Checkbox
        label={t("advanced")}
        hint={stuck ? t("advanced_only") : undefined}
        disabled={stuck}
        bind:checked={advanced}
        onchange={showPlain}
      />
    </fieldset>
    <Input label={t("prompt")} multiline bind:value={prompt} />
    <Select
      label={t("conversation")}
      options={places}
      bind:value={conversation}
      onchange={(value) => {
        if (value === EACH && !title) title = `${name.trim() || bot} ({date})`;
      }}
    />
    {#if conversation === EACH}
      <Input label={t("new_title")} hint={t("new_title_help")} autocomplete="off" bind:value={title} />
    {/if}
    <Select
      label={t("overlap")}
      options={[
        { value: "skip", label: t("overlap_skip") },
        { value: "allow", label: t("overlap_allow") },
      ]}
      bind:value={overlap}
    />
    <Checkbox label={t("catch_up")} hint={t("catch_up_hint")} bind:checked={catchUp} />
    {#if failed}<Notice tone="danger" role="alert">{failed}</Notice>{/if}
    <div class="end">
      <Button onclick={onclose}>{t("cancel")}</Button>
      <Button type="submit" variant="primary" {busy} disabled={!complete}>{t(old ? "save" : "add")}</Button>
    </div>
  </form>
</Modal>

<style>
  fieldset {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
    margin: 0;
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }
  legend {
    padding: 0 var(--space-1);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .plain {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 170px), 1fr));
    gap: var(--space-3);
  }
  .days {
    display: grid;
    grid-template-columns: repeat(7, minmax(0, 1fr));
    gap: var(--space-1);
  }
  .days button {
    min-height: var(--touch);
    padding: 0;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 500;
    cursor: pointer;
  }
  .days button[aria-pressed="true"] {
    border-color: var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .note {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .bad {
    color: var(--danger-text);
    font-size: var(--text-xs);
  }
  .end {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  /* A long title of a conversation does not widen the window. */
  form :global(select) {
    width: 100%;
    min-width: 0;
  }
</style>
