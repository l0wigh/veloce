<script lang="ts">
  import type { CronJob } from "../../lib/proto/CronJob";
  import type { Overlap } from "../../lib/proto/Overlap";
  import { router } from "../../lib/router/router.svelte";
  import { bots, cronjobs, prefs, session } from "../../lib/stores";
  import {
    Button, Card, Checkbox, confirm, errorText, Input, Notice, ScrollX, Section, Select, Spinner,
    showError, toasts,
  } from "../../lib/ui";
  import { t } from "./messages";

  let failed = $state("");
  let refreshing = $state(false);
  let busy = $state.raw<Record<string, boolean>>({});

  // The form of a new job.
  let bot = $state("");
  let name = $state("");
  let schedule = $state("");
  let prompt = $state("");
  let conversation = $state("");
  let onOverlap = $state<Overlap>("skip");
  let adding = $state(false);

  const botOptions = $derived(bots.names.map((b) => ({ value: b, label: b })));
  const overlapOptions: { value: Overlap; label: string }[] = $derived([
    { value: "skip", label: t("cron_overlap_skip") },
    { value: "allow", label: t("cron_overlap_allow") },
  ]);
  const complete = $derived(
    bot !== "" && name.trim() !== "" && schedule.trim() !== "" && prompt.trim() !== "",
  );

  const working = (key: string, on: boolean) => (busy = { ...busy, [key]: on });

  // No notification carries the jobs: a run of the watcher, or a job added by a
  // bot, only shows at the next load.
  const EVERY = 30_000;

  /** `quiet`: the periodic load, which does not turn the button busy. */
  async function refresh(quiet = false) {
    if (!quiet) refreshing = true;
    try {
      await cronjobs.refresh();
      failed = "";
    } catch (e) {
      failed = errorText(e);
    } finally {
      if (!quiet) refreshing = false;
    }
  }

  // At the opening of the page, then every 30 s while it is open and shown.
  $effect(() => {
    if (!session.can("cron.list")) return;
    void refresh();
    const timer = setInterval(() => {
      if (!document.hidden) void refresh(true);
    }, EVERY);
    return () => clearInterval(timer);
  });

  /** Day and time, the time alone today. */
  function when(seconds: number | null | undefined): string {
    if (!seconds) return "-";
    const date = new Date(seconds * 1000);
    const today = date.toDateString() === new Date().toDateString();
    return new Intl.DateTimeFormat(
      prefs.locale,
      today ? { timeStyle: "short" } : { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" },
    ).format(date);
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    if (!complete) return;
    adding = true;
    try {
      await cronjobs.add({
        bot,
        name: name.trim(),
        schedule: schedule.trim(),
        prompt: prompt.trim(),
        conversation: conversation.trim() || undefined,
        on_overlap: onOverlap,
      });
      name = "";
      schedule = "";
      prompt = "";
      conversation = "";
      onOverlap = "skip";
      toasts.show(t("cron_added"), "ok");
    } catch (e) {
      showError(e);
    } finally {
      adding = false;
    }
  }

  async function enable(job: CronJob, on: boolean) {
    working(`enable:${job.id}`, true);
    try {
      await cronjobs.enable(job.id, on);
    } catch (e) {
      showError(e);
      // The box toggled before the server answered: show the truth again.
      await cronjobs.refresh().catch(() => {});
    } finally {
      working(`enable:${job.id}`, false);
    }
  }

  async function run(job: CronJob) {
    working(`run:${job.id}`, true);
    try {
      const task = await cronjobs.run(job.id);
      toasts.show(t("cron_run_started", { ticket: task.id }), "ok");
    } catch (e) {
      showError(e);
    } finally {
      working(`run:${job.id}`, false);
    }
  }

  async function remove(job: CronJob) {
    const ok = await confirm({
      title: t("cron_remove_title", { name: job.id }),
      message: t("cron_remove_text"),
      confirmLabel: t("remove"),
      danger: true,
    });
    if (!ok) return;
    working(`remove:${job.id}`, true);
    try {
      await cronjobs.remove(job.id);
      toasts.show(t("cron_removed", { name: job.id }), "ok");
    } catch (e) {
      showError(e);
    } finally {
      working(`remove:${job.id}`, false);
    }
  }
</script>

{#if session.can("cron.list")}
  <Section title={t("cron_title")}>
    <p class="muted">{t("cron_help")}</p>
    {#if failed}
      <Notice tone="danger" role="alert">
        {failed}
        {#snippet action()}<Button small onclick={() => refresh()}>{t("retry")}</Button>{/snippet}
      </Notice>
    {/if}
    <Card>
      {#if cronjobs.list.length}
        <ScrollX>
          <table aria-label={t("cron_title")}>
            <thead>
              <tr>
                <th scope="col">{t("cron_bot")}</th>
                <th scope="col">{t("cron_name")}</th>
                <th scope="col">{t("cron_schedule")}</th>
                <th scope="col">{t("cron_next")}</th>
                <th scope="col">{t("cron_last")}</th>
                <th scope="col">{t("cron_ticket")}</th>
                <th scope="col"><span class="hidden">{t("cron_actions")}</span></th>
              </tr>
            </thead>
            <tbody>
              {#each cronjobs.list as job (job.id)}
                <tr>
                  <td>{job.bot}</td>
                  <td class="job">
                    <b>{job.name}</b>
                    <p class="prompt">{job.prompt}</p>
                    <small class="muted">
                      {#if job.conversation}
                        <a href="/c/{job.conversation}" onclick={router.follow}>
                          {t(job.dedicated ? "cron_in_dedicated" : "cron_in_conversation", {
                            id: job.conversation,
                          })}
                        </a>
                      {:else}
                        {t("cron_dedicated_later")}
                      {/if}
                      · {t(job.on_overlap === "allow" ? "cron_busy_allow" : "cron_busy_skip")}
                      · {t(job.catch_up ? "cron_catch_up_on" : "cron_catch_up_off")}
                    </small>
                  </td>
                  <td class="mono">{job.schedule}</td>
                  <td>{when(job.next_run)}</td>
                  <td>{when(job.last_run)}</td>
                  <td>{job.last_ticket ? `#${job.last_ticket}` : "-"}</td>
                  <td class="actions">
                    <Checkbox
                      label={t("cron_enabled")}
                      checked={job.enabled}
                      disabled={busy[`enable:${job.id}`]}
                      onchange={(on) => enable(job, on)}
                    />
                    <Button
                      small
                      busy={busy[`run:${job.id}`]}
                      disabled={!job.enabled}
                      onclick={() => run(job)}
                    >
                      {t("cron_run")}
                    </Button>
                    <Button
                      small
                      variant="danger"
                      busy={busy[`remove:${job.id}`]}
                      onclick={() => remove(job)}
                    >
                      {t("remove")}
                    </Button>
                  </td>
                </tr>
              {/each}
            </tbody>
          </table>
        </ScrollX>
      {:else if cronjobs.loaded}
        <p class="muted">{t("cron_none")}</p>
      {:else if !failed}
        <Spinner />
      {/if}
      <div class="row">
        <Button small busy={refreshing} onclick={() => refresh()}>{t("cron_refresh")}</Button>
      </div>
    </Card>

    <Card>
      <form class="stack" onsubmit={add}>
        <Select label={t("cron_bot")} options={botOptions} bind:value={bot} />
        <Input label={t("cron_name")} autocomplete="off" bind:value={name} />
        <Input
          label={t("cron_schedule")}
          autocomplete="off"
          bind:value={schedule}
          hint={t("cron_schedule_help")}
        />
        <Input label={t("cron_prompt")} autocomplete="off" bind:value={prompt} />
        <Input
          label={t("cron_conversation")}
          autocomplete="off"
          bind:value={conversation}
          hint={t("cron_conversation_help")}
        />
        <Select label={t("cron_overlap")} options={overlapOptions} bind:value={onOverlap} />
        <div>
          <Button type="submit" variant="primary" busy={adding} disabled={!complete}>
            {t("cron_add")}
          </Button>
        </div>
      </form>
    </Card>
  </Section>
{:else if session.info}
  <Section title={t("cron_title")}>
    <p>{t("unsupported")}</p>
  </Section>
{/if}

<style>
  table {
    width: 100%;
    border-collapse: collapse;
  }
  th,
  td {
    padding: var(--space-2) var(--space-3);
    border-bottom: 1px solid var(--border);
    text-align: left;
    font-size: var(--text-sm);
  }
  th {
    color: var(--text-2);
    font-weight: 600;
  }
  td {
    vertical-align: top;
  }
  .job {
    min-width: 16rem;
    max-width: 28rem;
  }
  .prompt {
    margin: var(--space-1) 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .actions {
    white-space: nowrap;
  }
  .hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
