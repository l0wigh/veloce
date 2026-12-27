<script lang="ts">
  import { router } from "../../lib/router/router.svelte";
  import type { Pulse } from "../../lib/proto/Pulse";
  import type { PulseTool } from "../../lib/proto/PulseTool";
  import ProcessesButton from "../../lib/shell/ProcessesButton.svelte";
  import UpdateButton from "../../lib/shell/UpdateButton.svelte";
  import { bots, conversations, overview, pendingRequests, session, ui } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, BusyBars, EmptyState, Loading, Page, Icon, Section,
    showError,
  } from "../../lib/ui";
  import { describe, title as toolTitle } from "../chat/tools";
  import { baseName } from "../chat/toolkit";
  import { keyOf } from "../permissions/queue";
  import { asks, canRestart, canStop, elapsed, taskDuration, taskResult, type Ask, type AskKind } from "./logic";
  import { t } from "./messages";
  import Tag from "./Tag.svelte";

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

  /** The colour of what is asked: amber for a permission only. */
  const askTone = (kind: AskKind) =>
    kind === "permission" ? "warn"
    : kind === "plan_proposed" || kind === "plan_reported" ? "plan"
    : kind === "questions" || kind === "goal_reported" ? "work"
    : "neutral";

  /**
   * Nothing is answered from this page, where the request is cut short: the
   * window shows it whole. It would show another one if it did not know this
   * one yet; the conversation has it then.
   */
  function examine(a: Ask) {
    if (!a.callId) return;
    const key = keyOf({ conversation: a.conversation, callId: a.callId });
    if (pendingRequests().some((p) => keyOf(p) === key)) ui.review(key);
    else router.navigate(`/c/${a.conversation}`);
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
  const taskStateTone = (state: string): "neutral" | "work" | "ok" | "danger" =>
    state === "running" ? "work" : state === "done" ? "ok" : state === "stopped" ? "neutral" : "danger";
  const taskKindLabel = (kind: string) =>
    kind === "ask" ? t("task_ask") : kind === "cron" ? t("task_cron") : t("task_subagent");
  /** A tool in plain words. The name of the bot asked is not in a pulse. */
  const toolLabel = (name: string) => {
    const base = baseName(name);
    return base === "ask" ? t("task_ask")
      : base === "ask_user" ? t("tool_ask_user")
      : toolTitle(describe(name, null));
  };
</script>

{#snippet tool(call: PulseTool)}
  <span class="tool" data-status={call.status}>
    {#if call.status === "running"}<BusyBars label={toolStatus(call)} />{/if}
    <span class="tool-name">{toolLabel(call.name)}</span>
    {#if call.summary}<span class="muted" aria-hidden="true">·</span><span class="tool-summary" title={call.summary}>{call.summary}</span>{/if}
    {#if call.status !== "running"}
      <Tag tone={call.status === "ok" ? "ok" : "danger"}>{toolStatus(call)}</Tag>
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
      <Section title="{t("waiting")} ({items.length})">
        <ul>
          {#each items as a (a.key)}
            <li class="ask" data-kind={a.kind}>
              <a href="/c/{a.conversation}" onclick={router.follow} aria-label="{t("open")}: {title(a.conversation)}">
                <BotFrame size="md" bot={a.bot}>
                  <Avatar bot={a.bot} size={24} state={a.kind === "permission" ? "permission" : "idle"} />
                </BotFrame>
                <span class="text">
                  <span class="line"><b>{a.bot}</b><Tag tone={askTone(a.kind)}>{label(a)}</Tag></span>
                  <span class="sub">{title(a.conversation)}</span>
                  {#if a.detail}<span class="detail" title={a.detail}>{a.detail}</span>{/if}
                </span>
                {#if !a.callId}<span class="go"><Icon name="chevron" size={16} /></span>{/if}
              </a>
              {#if a.kind === "permission" && a.callId}
                <Button
                  small
                  variant="primary"
                  aria-label={t("examine_of", { bot: a.bot, title: title(a.conversation) })}
                  onclick={() => examine(a)}
                >
                  {t("examine")}
                </Button>
              {/if}
            </li>
          {/each}
        </ul>
      </Section>
    {/if}

    {#if active.length > 0}
      <Section title="{t("active")} ({active.length})">
        <ul>
          {#each active as p (p.conversation)}
            <li class="work" data-conversation={p.conversation}>
              <div class="head">
                <BotFrame size="md" bot={p.bot}><Avatar bot={p.bot} size={24} state={avatarState(p)} /></BotFrame>
                <a class="who" href="/c/{p.conversation}" onclick={router.follow}>
                  <b>{p.bot}{#if bots.roles[p.bot]}<span class="role muted"> · {bots.roles[p.bot]}</span>{/if}</b>
                  <span class="muted">{title(p.conversation)}</span>
                </a>
              </div>
              <div class="chips">
                {#if blocked(p) || p.state === "running"}
                  <Tag tone={blocked(p) ? "warn" : "work"}>
                    {blocked(p) ? t("needs_ok") : t("running")}
                  </Tag>
                {/if}
                {#if p.turn_started_at !== undefined}
                  <span class="timer">{since(p.turn_started_at)}</span>
                {/if}
                {#if p.goal}<Tag>{t("goal", { phase: goalPhase(p.goal) })}</Tag>{/if}
                {#if p.plan}<Tag tone="plan">{t("plan", { phase: planPhase(p.plan) })}</Tag>{/if}
              </div>
              {#if p.last_tool}{@render tool(p.last_tool)}{/if}
              {#if p.calls?.length}
                <ul class="calls" aria-label={t("calls")}>
                  {#each p.calls as call (call.call_id ?? call.ticket ?? call.started_at)}
                    <li class="call">
                      <span class="call-head">
                        <BotFrame size="xs" bot={call.bot}><Avatar bot={call.bot} size={14} state="stream" /></BotFrame>
                        <b>{call.bot}</b>
                        {#if call.background}<Tag>{t("background")}</Tag>{/if}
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
                    {#if refused(p) > 0}<Tag tone="danger">{t("judge_refused", { n: refused(p) })}</Tag>{/if}
                  </summary>
                  <ul>
                    {#each verdicts(p) as j (j.call_id + j.at)}
                      <li class:no={!j.allowed}>
                        <span class="mark" aria-hidden="true"><Icon name={j.allowed ? "check" : "cross"} /></span>
                        <span class="reason" title={j.reason}>
                          <b>{j.tool ? toolLabel(j.tool) : ""}</b> {j.allowed ? t("allowed") : t("refused")} · {j.reason}
                        </span>
                      </li>
                    {/each}
                  </ul>
                </details>
              {/if}
            </li>
          {/each}
        </ul>
      </Section>
    {/if}

    {#if tasks.length > 0}
      <Section title="{t("tasks")} ({tasks.length})">
        <ul>
          {#each tasks as task (task.id)}
            <li class="task" data-state={task.state}>
              <div class="task-head">
                <span class="task-id">#{task.id}</span>
                <b>{task.thread ? `${task.target} · ${task.thread}` : task.target}</b>
                <Tag tone={taskStateTone(task.state)}>{taskStateLabel(task.state)}</Tag>
                {#if task.is_error}<Tag tone="danger">{t("task_error")}</Tag>{/if}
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
                  <Button small class="stop" busy={taskBusy === task.id} onclick={() => stopTask(task.conversation, task.id)}>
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
        <ul>
          {#each resting as p (p.conversation)}
            <li class="ask">
              <a href="/c/{p.conversation}" onclick={router.follow}>
                <BotFrame size="sm" bot={p.bot}><Avatar bot={p.bot} size={16} /></BotFrame>
                <span class="text">
                  <span class="line"><b>{p.bot}</b><span class="sub">{title(p.conversation)}</span></span>
                  {#if p.last_tool}<span class="detail">{toolLabel(p.last_tool.name)}{#if p.last_tool.summary} · {p.last_tool.summary}{/if}</span>{/if}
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
  /* Flat lists: a filet above, one between two rows. */
  ul {
    margin: 0;
    padding: 0;
    border-top: var(--hairline) solid var(--border);
    list-style: none;
  }
  .ask,
  .work,
  .task {
    min-width: 0;
    padding: 10px 0;
    border-bottom: var(--hairline) solid var(--border);
  }
  .muted {
    color: var(--text-2);
  }
  b {
    font-weight: 600;
  }
  .ask {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .ask a {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 10px;
    min-width: 0;
    min-height: var(--touch-target);
    color: inherit;
    text-decoration: none;
  }
  @media (hover: hover) and (pointer: fine) {
    .ask a:hover b,
    .who:hover b {
      color: var(--accent-text);
    }
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .line {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    font-size: var(--text-md);
  }
  .line b,
  .sub,
  .detail,
  .tool-summary,
  .tool-name,
  .reason {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .sub {
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .detail {
    color: var(--text-2);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
  .go {
    display: flex;
    flex-shrink: 0;
    color: var(--text-3);
  }
  .work {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .who {
    display: flex;
    flex: 1;
    flex-direction: column;
    justify-content: center;
    min-width: 0;
    min-height: var(--touch-target);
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
  .who > span {
    font-size: var(--text-sm);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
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
    font-size: var(--text-xs);
  }
  .tool-name {
    flex-shrink: 0;
    max-width: 40%;
    font-weight: 600;
  }
  .tool-summary {
    flex: 1;
    color: var(--text-2);
    font-family: var(--font-mono);
  }
  /* The calls, stacked and spaced, with no rail (as in the chat since 0.9.1). */
  .calls {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    border-top: 0;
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
    color: var(--text-2);
    font-size: var(--text-sm);
    font-weight: 600;
    line-height: var(--touch-target);
    cursor: pointer;
  }
  .judge summary {
    font-weight: 500;
    line-height: var(--touch-sm);
  }
  @media (max-width: 799px) {
    .judge summary {
      line-height: var(--touch-target);
    }
  }
  .judge ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    margin-top: var(--space-1);
    border-top: 0;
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
    border-radius: var(--radius-xs);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  .mark {
    display: inline-flex;
    flex-shrink: 0;
  }
  .reason {
    flex: 1;
  }
  /* The key on the right of its task. */
  .task {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: center;
    gap: 2px var(--space-3);
    min-height: 56px;
  }
  .task > * {
    grid-column: 1;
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
  }
  .task-detail {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-1);
    min-width: 0;
    overflow-wrap: anywhere;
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
    color: var(--danger-text);
  }
  .task-actions {
    display: flex;
    grid-row: 1 / span 3;
    grid-column: 2;
  }
  .task-actions :global(.key.stop) {
    color: var(--danger-text);
  }
</style>
