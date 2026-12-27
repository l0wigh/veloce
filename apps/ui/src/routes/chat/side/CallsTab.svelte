<script lang="ts">
  import { bots, ui } from "../../../lib/stores";
  import type { SideTab } from "../../../lib/stores/sidePanel.svelte";
  import { copyOf } from "../../../lib/stores/transcript";
  import { Avatar, Button } from "../../../lib/ui";
  import { keyOf } from "../../permissions/queue";
  import { visible } from "../../permissions/visible";
  import { lasted } from "../format";
  import { baseName } from "../toolkit";
  import { botLabel, type ToolStatus } from "../tools";
  import TurnView from "../TurnView.svelte";
  import { answerOf, callStatus, excerpt, waitingId, type BotCall } from "./derive";
  import { t } from "./messages";
  import { revealer, rowId } from "./reveal.svelte";

  let { id, calls, view }: { id: number; calls: BotCall[]; view: { tab: SideTab; target?: string } } = $props();

  // The latest first: what runs now is at the top.
  const latest = $derived(calls.toReversed());
  const lit = revealer(
    () => view.target && view,
    () => latest.find((c) => c.block?.callId === view.target)?.key,
  );
  let opened = $state<Record<string, boolean>>({});

  const isNote = (call: BotCall) => !!call.block && baseName(call.block.name) === "send";
  function label(call: BotCall, status: ToolStatus): string {
    if (status === "done" && isNote(call)) return t("call_sent");
    const { startedAt, endedAt } = call.turn ?? {};
    // Only what the server or the live stream timed.
    const took = status !== "running" && status !== "waiting" && startedAt && endedAt ? ` · ${lasted(endedAt - startedAt)}` : "";
    return t(`call_${status === "background" ? "running" : status}`) + took;
  }
</script>

<ul>
  {#each latest as call (call.key)}
    {@const status = callStatus(call)}
    {@const waiting = waitingId(call)}
    {@const answer = answerOf(call)}
    {@const bot = copyOf(call.bot)?.bot ?? call.bot}
    <li id={rowId(call.key)} class:lit={lit.is(call.key)}>
      <div class="head">
        <span class="mini"><Avatar {bot} look={bots.names.includes(bot) ? undefined : call.turn?.look} size={12} /></span>
        <strong>{visible(botLabel(call.bot, call.thread))}</strong>
        <span class="status {status}">{label(call, status)}</span>
      </div>
      <p class="muted">{t(isNote(call) ? "call_note" : "call_by", { bot: visible(botLabel(call.from)) })}</p>
      {#if !opened[call.key]}
        {#if call.request}<p>{visible(excerpt(call.request))}</p>{/if}
        {#if answer}<p class="answer">{visible(excerpt(answer))}</p>{/if}
      {/if}
      {#if waiting}
        <div class="review">
          <Button small onclick={() => ui.review(keyOf({ conversation: id, callId: waiting }))}>{t("call_review")}</Button>
        </div>
      {/if}
      {#if call.turn || call.request.length > 280}
        <details bind:open={() => opened[call.key] ?? false, (open) => (opened[call.key] = open)}>
          <summary>{t("call_details")}</summary>
          <!-- Built only when opened, with the views of the thread. -->
          {#if opened[call.key]}
            {#if call.turn}
              <TurnView turn={call.turn} nested whole ask={{ from: call.from, question: call.request || undefined }} />
            {:else}
              <p>{visible(call.request)}</p>
            {/if}
          {/if}
        </details>
      {/if}
    </li>
  {/each}
</ul>

<style>
  ul {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin: 0;
    padding: 14px;
    list-style: none;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    transition: background-color var(--dur-panel) ease;
  }
  li.lit {
    border-color: var(--accent-border);
    background: var(--accent-soft);
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
  .mini {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: var(--mini-chip);
    height: var(--mini-chip);
    border: 1px solid var(--border-strong);
    border-radius: var(--frame-radius-xs);
    background: var(--canvas);
  }
  strong {
    min-width: 0;
    font-size: var(--text-ui);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .status {
    flex-shrink: 0;
    margin-left: auto;
    padding: 2px 7px;
    border: 1px solid var(--border);
    border-radius: var(--radius-xs);
    background: var(--canvas);
    color: var(--text-2);
    font-size: var(--text-2xs);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
  .status.running {
    border-color: var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .status.done {
    border-color: var(--success-border);
    background: var(--success-soft);
    color: var(--success-text);
  }
  /* Amber: the human is asked for consent. */
  .status.waiting {
    border-color: var(--warn-border);
    background: var(--accent-warn-soft);
    color: var(--warn-text);
  }
  .status.failed,
  .status.refused {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  .review :global(.key) {
    --bg: var(--accent-warn-soft);
    --bg-hover: var(--accent-warn-soft);
    --edge: var(--warn-border);
    --ink: var(--warn-text);
  }
  p {
    margin: 0;
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
    white-space: pre-line;
  }
  .answer {
    padding-left: var(--space-2);
    border-left: 2px solid var(--border-strong);
    color: var(--text-2);
  }
  summary {
    width: fit-content;
    padding: var(--space-1) 0;
    color: var(--text-2);
    font-size: var(--text-xs);
    cursor: pointer;
  }
  details[open] > summary {
    margin-bottom: var(--space-2);
  }
  @media (max-width: 799px) {
    summary {
      padding: 11px 0;
    }
  }
</style>
