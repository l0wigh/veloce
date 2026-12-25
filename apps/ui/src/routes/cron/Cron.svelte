<script lang="ts">
  import type { CronJob } from "../../lib/proto/CronJob";
  import type { TaskInfo } from "../../lib/proto/TaskInfo";
  import { router } from "../../lib/router/router.svelte";
  import { bots, client, conversations, cronjobs, overview, prefs, session } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, Chip, confirm, EmptyState, errorText, Icon, Loading, Notice, Page,
    showError, toasts,
  } from "../../lib/ui";
  import { taskDuration, taskResult } from "../overview/logic";
  import CronForm from "./CronForm.svelte";
  import { t } from "./messages";
  import { sayable } from "./words";

  const supported = $derived(session.can("cron.list"));
  let failed = $state("");
  /** The window of a new job, or of the one to change. */
  let form = $state.raw<{ job?: CronJob } | null>(null);
  let busy = $state("");

  async function load() {
    try {
      await cronjobs.load();
      failed = "";
    } catch (e) {
      failed = errorText(e);
    }
  }

  /** The time zone of the server, such as `UTC+01:00`: the spending limits give it. */
  let zone = $state("");
  $effect(() => {
    if (!supported || !session.can("spending.get")) return;
    client.call("spending.get", {}).then(
      (spending) => (zone = spending.timezone),
      () => {}, // The words say "the server" without it.
    );
  });

  // No notification carries the jobs, but the pulses carry their tickets: a run
  // that starts or ends shows at once. The rest (a job made by a bot, the next
  // run) is read again every 30 s while the page is shown.
  const EVERY = 30_000;
  const signal = $derived(
    overview.tasks.filter((k) => k.kind === "cron").map((k) => `${k.id}${k.state}`).join(),
  );
  $effect(() => {
    void signal;
    if (!supported) return;
    void load();
    const timer = setInterval(() => {
      if (!document.hidden) void load();
    }, EVERY);
    return () => clearInterval(timer);
  });

  const live = (runs: TaskInfo[]) => runs.filter((run) => run.state === "running");
  const working = $derived(cronjobs.list.some((job) => live(cronjobs.runs(job)).length > 0));
  let now = $state(Date.now());
  $effect(() => {
    if (!working) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  /** Day and time, the time alone today. */
  function when(ms: number): string {
    const date = new Date(ms);
    const today = date.toDateString() === new Date().toDateString();
    return new Intl.DateTimeFormat(
      prefs.locale,
      today
        ? { timeStyle: "short" }
        : { weekday: "short", day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" },
    ).format(date);
  }

  const outcome = (run: TaskInfo) => (run.state === "done" && run.is_error ? "failed" : run.state);
  const tone = (run: TaskInfo) =>
    ({ running: "accent", done: "ok", failed: "danger", stopped: "neutral", interrupted: "danger" } as const)[
      outcome(run)
    ];

  /** One action at a time on a job; the page then shows what the server has. */
  async function act(key: string, action: () => Promise<unknown>, done = "") {
    busy = key;
    try {
      await action();
      if (done) toasts.show(done, "ok");
    } catch (e) {
      showError(e);
    } finally {
      busy = "";
      await load();
    }
  }

  const stop = (job: CronJob, runs: TaskInfo[]) =>
    act(
      `stop:${job.id}`,
      () => Promise.all(live(runs).map((run) => cronjobs.stop(run))),
      t(job.dedicated ? "stopped" : "stopped_shared"),
    );

  async function remove(job: CronJob) {
    const ok = await confirm({
      title: t("remove_title", { name: job.name }),
      message: t("remove_text"),
      confirmLabel: t("remove"),
      danger: true,
    });
    if (ok) await act(`remove:${job.id}`, () => cronjobs.remove(job.id), t("removed", { name: job.name }));
  }
</script>

<Page title={t("title")} subtitle={t("subtitle")}>
  {#snippet actions()}
    {#if supported && bots.names.length > 0}
      <Button variant="primary" onclick={() => (form = {})}>+ {t("new")}</Button>
    {/if}
  {/snippet}

  {#if !supported}
    {#if session.info}<EmptyState title={t("title")} message={t("old_server")} />{:else}<Loading />{/if}
  {:else}
    {#if failed}
      <Notice tone="danger" role="alert">
        {failed}
        {#snippet action()}<Button small onclick={load}>{t("retry")}</Button>{/snippet}
      </Notice>
    {/if}
    {#if cronjobs.list.length > 0}
      <p class="note">{zone ? t("zone_page_now", { zone }) : t("zone_page")}</p>
      <ul class="jobs">
        {#each cronjobs.list as job (job.id)}
          {@const runs = cronjobs.runs(job)}
          {@const running = live(runs).length > 0}
          {@const said = sayable(job.schedule)}
          {@const last = runs.find((run) => run.id === job.last_ticket)}
          <li>
            <article class="job" data-job={job.id} aria-label={job.name}>
              <div class="head">
                <BotFrame size="md" bot={job.bot}>
                  <Avatar bot={job.bot} size={24} state={running ? "stream" : "idle"} />
                </BotFrame>
                <div class="who">
                  <div class="name">
                    <h2>{job.name}</h2>
                    <Chip tone={running ? "accent" : job.enabled ? "ok" : "neutral"}>
                      {t(running ? "running" : job.enabled ? "active" : "paused")}
                    </Chip>
                  </div>
                  <span class="muted">{job.bot}</span>
                </div>
              </div>
              <p class="when">
                <Icon name="clock" size={14} />
                {#if said}<strong>{said}</strong>{/if}
                <span class="mono" class:muted={said}>{job.schedule}</span>
              </p>
              {#if job.missed_run}
                <Notice tone="danger" role="alert">
                  <strong>{t("missed", { when: when(job.missed_run * 1000) })}</strong>
                  <span class="why">{job.missed_why ?? t("missed_server")}</span>
                </Notice>
              {:else if last && ["failed", "interrupted"].includes(outcome(last))}
                <Notice tone="danger" role="alert">
                  <strong>{t(outcome(last) === "failed" ? "last_failed" : "last_interrupted", { when: when(last.created) })}</strong>
                  {#if last.result}<span class="why">{taskResult(last, 300)}</span>{/if}
                </Notice>
              {/if}
              <p class="prompt">{job.prompt}</p>
              <dl>
                <div>
                  <dt>{t("next")}</dt>
                  <dd>{job.enabled && job.next_run ? when(job.next_run * 1000) : "-"}</dd>
                </div>
                <div>
                  <dt>{t("last")}</dt>
                  <dd>{job.last_run ? when(job.last_run * 1000) : t("never")}</dd>
                </div>
                <div>
                  <dt>{t("conversation")}</dt>
                  <dd>
                    {#if job.conversation}
                      <a href="/c/{job.conversation}" onclick={router.follow}>
                        {conversations.get(job.conversation)?.title || `#${job.conversation}`}
                      </a>
                    {:else if !job.title}
                      {t("conversation_later")}
                    {/if}
                  </dd>
                </div>
              </dl>
              {#if job.title}<p class="note">{t("each_run", { title: job.title })}</p>{/if}
              {#if job.on_overlap === "allow"}<p class="note">{t("overlap_allow_note")}</p>{/if}
              {#if job.catch_up}<p class="note">{t("catch_up_note")}</p>{/if}
              {#if runs.length > 0}
                <details>
                  <summary>
                    {job.title ? t("history_conversation") : job.dedicated ? t("history", { n: runs.length }) : t("history_last")}
                  </summary>
                  {#if job.title}<p class="note">{t("earlier_note")}</p>{/if}
                  {#if !job.dedicated}<p class="note">{t("shared_note")}</p>{/if}
                  <ul class="runs">
                    {#each runs as run (run.id)}
                      <li data-state={run.state}>
                        <span class="line">
                          <span>{when(run.created)}</span>
                          <Chip tone={tone(run)}>{t(`state_${outcome(run)}`)}</Chip>
                          <span class="muted">{taskDuration(run, now)}</span>
                          <span class="muted mono">#{run.id}</span>
                        </span>
                        {#if run.result}
                          <span class="result" class:error={run.is_error}>{taskResult(run, 300)}</span>
                        {/if}
                      </li>
                    {/each}
                  </ul>
                </details>
              {/if}
              <div class="actions">
                {#if running}
                  <Button small variant="danger" busy={busy === `stop:${job.id}`} onclick={() => stop(job, runs)}>
                    {t("stop")}
                  </Button>
                {/if}
                {#if !running || job.on_overlap === "allow"}
                  <Button
                    small
                    busy={busy === `run:${job.id}`}
                    disabled={!job.enabled}
                    onclick={() => act(`run:${job.id}`, () => cronjobs.run(job.id), t("run_started"))}
                  >
                    {t("run")}
                  </Button>
                {/if}
                {#if session.can("cron.update")}
                  <Button small onclick={() => (form = { job })}>{t("edit")}</Button>
                {/if}
                <Button
                  small
                  busy={busy === `enable:${job.id}`}
                  onclick={() => act(`enable:${job.id}`, () => cronjobs.enable(job.id, !job.enabled))}
                >
                  {t(job.enabled ? "pause" : "resume")}
                </Button>
                <Button small variant="danger" busy={busy === `remove:${job.id}`} onclick={() => remove(job)}>
                  {t("remove")}
                </Button>
              </div>
            </article>
          </li>
        {/each}
      </ul>
    {:else if cronjobs.loaded}
      <EmptyState title={t("none_title")} message={t("none_message")} />
    {:else if !failed}
      <Loading />
    {/if}
  {/if}
</Page>

{#if form}
  <CronForm
    job={form.job}
    {zone}
    onclose={() => {
      form = null;
      void load();
    }}
  />
{/if}

<style>
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .jobs {
    gap: 0;
    border-top: 1px solid var(--border);
  }
  .job {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
    padding: var(--space-4) 0;
    border-bottom: 1px solid var(--border);
  }
  .name,
  .when {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-2);
  }
  .when {
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .when strong {
    font-weight: 600;
  }
  .when .mono {
    font-size: var(--text-xs);
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .who {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
    font-size: var(--text-sm);
  }
  h2 {
    margin: 0;
    font-size: var(--text-md);
    font-weight: 650;
  }
  .why {
    display: block;
    margin-top: var(--space-1);
    font-size: var(--text-xs);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .prompt {
    display: -webkit-box;
    margin: 0;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    font-size: var(--text-sm);
  }
  dl {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: var(--space-3);
    margin: 0;
    font-size: var(--text-sm);
  }
  dl div {
    min-width: 0;
  }
  dt {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  dd a {
    display: inline-flex;
    align-items: center;
    min-height: var(--touch-target);
    margin-block: -10px;
  }
  .note {
    margin: 0;
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  summary {
    display: flex;
    align-items: center;
    min-height: var(--touch-target);
    color: var(--text-2);
    font-size: var(--text-sm);
    font-weight: 600;
    cursor: pointer;
  }
  summary::before {
    content: "▸";
    width: 1.2em;
  }
  details[open] > summary::before {
    content: "▾";
  }
  .runs {
    gap: 0;
    max-height: 320px;
    overflow-y: auto;
  }
  .runs li {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    padding: var(--space-2) 0;
    border-top: 1px solid var(--border);
    font-size: var(--text-sm);
  }
  .line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .result {
    color: var(--text-2);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }
  .result.error {
    color: var(--danger-text);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>
