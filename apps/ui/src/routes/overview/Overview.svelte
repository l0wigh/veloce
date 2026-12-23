<script lang="ts">
  import { router } from "../../lib/router/router.svelte";
  import type { Pulse } from "../../lib/proto/Pulse";
  import type { PulseTool } from "../../lib/proto/PulseTool";
  import ProcessesButton from "../../lib/shell/ProcessesButton.svelte";
  import UpdateButton from "../../lib/shell/UpdateButton.svelte";
  import { bots, chats, conversations, overview, session } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, BusyBars, Card, Chip, EmptyState, Loading, Page, PixelIcon, Section,
    showError,
  } from "../../lib/ui";
  import { asks, canRestart, canStop, elapsed, taskDuration, taskResult, type Ask } from "./logic";
  import { t } from "./messages";

  const supported = $derived(session.can("overview.subscribe"));
  const items = $derived(asks(overview.waiting, conversations.list));
  const active = $derived(overview.active);
  const resting = $derived(overview.resting);
  const tasks = $derived(overview.tasks);

  // Durations tick once a second, only while a card or a task shows one.
  let now = $state(Date.now());
  $effect(() => {
    if (active.length === 0 && tasks.length === 0) return;
    now = Date.now();
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  const title = (id: number) => conversations.get(id)?.title || t("untitled");
  const since = (ms?: number) => (ms === undefined ? "" : t("for", { time: elapsed(now - ms) }));
  // A bot in the background may ask while the conversation itself is at rest.
  const blocked = (p: Pulse) => p.state === "permission" || !!p.permission;
  const avatarState = (p: Pulse) =>
    blocked(p) ? "permission" : p.state === "running" ? "stream" : "idle";
  const toolStatus = (tool: PulseTool) =>
    t(tool.status === "running" ? "tool_running" : tool.status === "ok" ? "tool_ok" : "tool_error");
  const goalPhase = (p: NonNullable<Pulse["goal"]>) =>
    t(({
      running: "goal_running",
      paused: "goal_paused_phase",
      reported: "goal_reported_phase",
      stopped: "goal_stopped",
      done: "goal_done",
    } as const)[p]);
  const planPhase = (p: NonNullable<Pulse["plan"]>) =>
    t(({
      proposed: "plan_proposed_phase",
      approved: "plan_approved",
      reported: "plan_reported_phase",
    } as const)[p]);
  const label = (a: Ask) =>
    a.kind === "questions" && a.count
      ? a.count === 1 ? t("questions_one") : t("questions_n", { n: a.count })
      : t(a.kind);
  /** Newest first, the five of them. */
  const verdicts = (p: Pulse) => [...(p.judged ?? [])].reverse();
  const refused = (p: Pulse) => (p.judged ?? []).filter((j) => !j.allowed).length;

  let answering = $state<string | null>(null);
  async function answer(a: Ask, allow: boolean) {
    if (!a.callId) return;
    answering = a.key;
    try {
      await chats.answer(a.conversation, a.callId, allow);
    } catch (e) {
      showError(e);
    } finally {
      answering = null;
    }
  }

  let taskBusy = $state<number | null>(null);
  async function stopTask(conversation: number, id: number) {
    taskBusy = id;
    try {
      await overview.stopTask(conversation, id);
    } catch (e) {
      showError(e);
    } finally {
      taskBusy = null;
    }
  }
  async function restartTask(conversation: number, id: number) {
    taskBusy = id;
    try {
      await overview.restartTask(conversation, id);
    } catch (e) {
      showError(e);
    } finally {
      taskBusy = null;
    }
  }

  const taskStateLabel = (state: string) => {
    switch (state) {
      case "running": return t("task_running");
      case "done": return t("task_done");
      case "stopped": return t("task_stopped");
      case "interrupted": return t("task_interrupted");
      default: return state;
    }
  };
  const taskStateTone = (state: string): "neutral" | "accent" | "ok" | "danger" | "info" =>
    state === "running" ? "ok" : state === "done" ? "neutral" : state === "stopped" ? "accent" : "danger";
  const taskKindLabel = (kind: string) =>
    kind === "ask" ? t("task_ask") : kind === "cron" ? t("task_cron") : t("task_subagent");
</script>

{#snippet tool(call: PulseTool)}
  <span class="tool" data-status={call.status}>
    {#if call.status === "running"}<BusyBars label={toolStatus(call)} />{/if}
    <span class="tool-name">{call.name}</span>
    {#if call.summary}<span class="tool-summary" title={call.summary}>{call.summary}</span>{/if}
    {#if call.status !== "running"}
      <Chip tone={call.status === "ok" ? "ok" : "danger"}>{toolStatus(call)}</Chip>
    {/if}
  </span>
{/snippet}

<Page title={t("title")} subtitle={t("subtitle")}>
  {#snippet actions()}
    <ProcessesButton place="topbar" />
    <UpdateButton place="topbar" />
  {/snippet}


  {#if !supported}
    {#if session.info}<EmptyState title={t("title")} message={t("old_server")} />{:else}<Loading />{/if}
  {:else if !overview.loaded}
    <Loading />
  {:else}
    {#if items.length > 0}
      <Section title={t("waiting")}>
        <ul class="asks">
          {#each items as a (a.key)}
            <li class="ask" class:urgent={a.kind === "permission"} data-kind={a.kind}>
              <a href="/c/{a.conversation}" onclick={router.follow} aria-label="{t("open")}: {title(a.conversation)}">
                <BotFrame size="sm" bot={a.bot}><Avatar bot={a.bot} size={16} /></BotFrame>
                <span class="text">
                  <span class="line"><b>{a.bot}</b> <span class="muted">{title(a.conversation)}</span></span>
                  {#if a.detail}<span class="detail" title={a.detail}>{a.detail}</span>{/if}
                </span>
                <Chip tone={a.kind === "permission" ? "accent" : a.kind === "unread" ? "neutral" : "ok"}>{label(a)}</Chip>
              </a>
              {#if a.kind === "permission" && a.callId}
                <span class="answers">
                  <Button small variant="success" disabled={answering === a.key} onclick={() => answer(a, true)}>
                    {t("allow")}
                  </Button>
                  <Button small variant="danger" disabled={answering === a.key} onclick={() => answer(a, false)}>
                    {t("deny")}
                  </Button>
                </span>
              {/if}
            </li>
          {/each}
        </ul>
      </Section>
    {/if}

    {#if active.length > 0}
      <Section title={t("active")}>
        <ul class="cards">
          {#each active as p (p.conversation)}
            <li>
              <Card class="work" data-conversation={p.conversation}>
                <div class="head">
                  <BotFrame size="md" bot={p.bot}><Avatar bot={p.bot} size={24} state={avatarState(p)} /></BotFrame>
                  <a class="who" href="/c/{p.conversation}" onclick={router.follow}>
                    <b>{p.bot}{#if bots.roles[p.bot]}<span class="role muted"> · {bots.roles[p.bot]}</span>{/if}</b>
                    <span class="muted">{title(p.conversation)}</span>
                  </a>
                </div>
                <div class="chips">
                  {#if blocked(p) || p.state === "running"}
                    <Chip tone={blocked(p) ? "accent" : "ok"}>
                      {blocked(p) ? t("needs_ok") : t("running")}
                    </Chip>
                  {/if}
                  {#if p.turn_started_at !== undefined}
                    <span class="timer">{since(p.turn_started_at)}</span>
                  {/if}
                  {#if p.goal}<Chip>{t("goal", { phase: goalPhase(p.goal) })}</Chip>{/if}
                  {#if p.plan}<Chip>{t("plan", { phase: planPhase(p.plan) })}</Chip>{/if}
                </div>
                {#if p.last_tool}{@render tool(p.last_tool)}{/if}
                {#if p.calls?.length}
                  <ul class="calls" aria-label={t("calls")}>
                    {#each p.calls as call (call.call_id ?? call.ticket ?? call.started_at)}
                      <li class="call">
                        <span class="call-head">
                          <BotFrame size="xs" bot={call.bot}><Avatar bot={call.bot} size={14} state="stream" /></BotFrame>
                          <b>{call.bot}</b>
                          {#if call.background}<Chip>{t("background")}</Chip>{/if}
                          <span class="timer">{since(call.started_at)}</span>
                        </span>
                        {#if call.last_tool}{@render tool(call.last_tool)}{/if}
                      </li>
                    {/each}
                  </ul>
                {/if}
                {#if p.judged?.length}
                  <details class="judge" open={refused(p) > 0}>
                    <summary>
                      {t("judge_n", { n: p.judged.length })}
                      {#if refused(p) > 0}<Chip tone="danger">{t("judge_refused", { n: refused(p) })}</Chip>{/if}
                    </summary>
                    <ul>
                      {#each verdicts(p) as j (j.call_id + j.at)}
                        <li class:no={!j.allowed}>
                          <span class="mark" aria-hidden="true"><PixelIcon name={j.allowed ? "check" : "cross"} /></span>
                          <span class="reason" title={j.reason}>
                            <b>{j.tool ?? ""}</b> {j.allowed ? t("allowed") : t("refused")} · {j.reason}
                          </span>
                        </li>
                      {/each}
                    </ul>
                  </details>
                {/if}
              </Card>
            </li>
          {/each}
        </ul>
      </Section>
    {/if}

    {#if tasks.length > 0}
      <Section title={t("tasks")}>
        <ul class="tasks">
          {#each tasks as task (task.id)}
            <li class="task" data-state={task.state}>
              <div class="task-head">
                <span class="task-id">#{task.id}</span>
                <b>{task.target}</b>
                <Chip tone={taskStateTone(task.state)}>{taskStateLabel(task.state)}</Chip>
                {#if task.is_error}<Chip tone="danger">{t("task_error")}</Chip>{/if}
                <span class="timer">{taskDuration(task, now)}</span>
              </div>
              <div class="task-detail">
                <span class="muted">{title(task.conversation)}</span>
                <span class="muted">·</span>
                <span class="muted">{taskKindLabel(task.kind)}</span>
                {#if task.caller !== task.target}
                  <span class="muted">·</span>
                  <span class="muted">{task.caller} →</span>
                {/if}
              </div>
              {#if task.result}
                <p class="task-result" class:error={task.is_error} title={task.result}>
                  {taskResult(task)}
                </p>
              {/if}
              <div class="task-actions">
                {#if canStop(task)}
                  <Button small variant="danger" busy={taskBusy === task.id} onclick={() => stopTask(task.conversation, task.id)}>
                    {t("task_stop")}
                  </Button>
                {/if}
                {#if canRestart(task)}
                  <Button small busy={taskBusy === task.id} onclick={() => restartTask(task.conversation, task.id)}>
                    {t("task_restart")}
                  </Button>
                {/if}
              </div>
            </li>
          {/each}
        </ul>
      </Section>
    {/if}

    {#if items.length === 0 && active.length === 0 && tasks.length === 0}
      <EmptyState title={t("nothing_title")} message={t("nothing_message")} />
    {/if}

    {#if resting.length > 0}
      <details class="rest">
        <summary>{t("resting")} ({resting.length})</summary>
        <ul class="asks">
          {#each resting as p (p.conversation)}
            <li class="ask">
              <a href="/c/{p.conversation}" onclick={router.follow}>
                <BotFrame size="sm" bot={p.bot}><Avatar bot={p.bot} size={16} /></BotFrame>
                <span class="text">
                  <span class="line"><b>{p.bot}</b> <span class="muted">{title(p.conversation)}</span></span>
                  {#if p.last_tool}<span class="detail">{p.last_tool.name} · {p.last_tool.summary}</span>{/if}
                </span>
              </a>
            </li>
          {/each}
        </ul>
      </details>
    {/if}
  {/if}
</Page>

<style>
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .cards {
    gap: var(--space-3);
  }
  .muted {
    color: var(--text-2);
  }
  b {
    font-weight: 650;
  }
  .ask {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
    padding: var(--space-2) var(--space-3);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-1);
  }
  .ask.urgent {
    border-color: color-mix(in srgb, var(--accent-warn) 45%, transparent);
  }
  .ask a {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
    min-height: var(--touch-sm);
    color: inherit;
    text-decoration: none;
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .line,
  .detail,
  .tool-summary,
  .tool-name,
  .reason {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .detail {
    color: var(--text-2);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .answers {
    display: flex;
    gap: var(--space-2);
  }
  :global(.work) {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
    overflow: hidden;
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
  }
  .who {
    display: flex;
    flex-direction: column;
    min-width: 0;
    color: inherit;
    text-decoration: none;
  }
  .who .role {
    font-weight: 400;
  }
  .who b,
  .who > span {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .timer {
    color: var(--text-2);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }
  .tool {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    font-size: var(--text-sm);
  }
  .tool-name {
    flex-shrink: 0;
    max-width: 40%;
    font-family: var(--font-mono);
    font-weight: 600;
  }
  .tool-summary {
    flex: 1;
    min-width: 0;
    color: var(--text-2);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  /* The calls, stacked and spaced, with no rail (as in the chat since 0.9.1). */
  .calls {
    gap: var(--space-2);
  }
  .call {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }
  .call-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    font-size: var(--text-sm);
  }
  .judge summary,
  .rest summary {
    min-height: var(--touch-sm);
    color: var(--text-2);
    font-size: var(--text-sm);
    font-weight: 600;
    cursor: pointer;
  }
  .judge ul {
    gap: var(--space-1);
    margin-top: var(--space-2);
  }
  .judge li {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    font-size: var(--text-xs);
  }
  .judge li.no {
    padding: var(--space-1) var(--space-2);
    border-radius: var(--radius-sm, 6px);
    background: var(--danger-soft);
    color: var(--danger);
  }
  .mark {
    display: inline-flex;
    flex-shrink: 0;
  }
  .reason {
    flex: 1;
    min-width: 0;
  }
  .rest ul {
    margin-top: var(--space-2);
  }
  .tasks {
    gap: var(--space-2);
  }
  .task {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
    padding: var(--space-2) var(--space-3);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-1);
  }
  .task-head {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
    font-size: var(--text-sm);
  }
  .task-id {
    color: var(--text-2);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .task-detail {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-1);
    font-size: var(--text-xs);
  }
  .task-result {
    margin: 0;
    overflow: hidden;
    color: var(--text-2);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .task-result.error {
    color: var(--danger);
  }
  .task-actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
</style>
