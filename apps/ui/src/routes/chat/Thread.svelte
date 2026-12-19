<script lang="ts">
  import type { ChatView } from "../../lib/stores/chats.svelte";
  import type { Awaited } from "../../lib/stores/transcript";
  import { Avatar, BotFrame, Button, EmptyState, Markdown, Spinner } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import { t } from "./messages";
  import AnswerCard from "./AnswerCard.svelte";
  import GoalCard from "./GoalCard.svelte";
  import McpLine from "./McpLine.svelte";
  import { mcpNotice } from "./mcpNotice";
  import NudgeLine from "./NudgeLine.svelte";
  import { cards } from "./plans";
  import { series } from "./questions";
  import TurnView from "./TurnView.svelte";
  import UserMessage from "./UserMessage.svelte";

  /** The messages of the conversation, in the column. */
  let {
    view,
    bot,
    folder,
    running,
    expected,
    undoable,
    undoing,
    onundo,
  }: {
    view: ChatView;
    bot: string;
    folder: string;
    running: boolean;
    expected: Awaited[];
    undoable: boolean;
    undoing: boolean;
    onundo: () => void;
  } = $props();

  const planned = $derived({
    id: view.id,
    cards: cards(view.items, view.conversation?.plan_state),
    running,
  });
  const asked = $derived({ id: view.id, series: series(view), running });
  const lastItem = $derived(view.items.at(-1));
  const answering = $derived(
    view.items.some((i) => i.kind === "turn" && i.status === "running"),
  );
</script>

{#if view.summary}
  <details class="summary">
    <summary>{t("summarized")}</summary>
    <Markdown source={view.summary} />
  </details>
{/if}
{#each view.items as item (item.key)}
  {#if item.kind === "user"}
    {@const answers = item.replied ? view.questions?.[item.replied.callId] : undefined}
    {#if item.replied && answers}
      <AnswerCard questions={answers} replies={item.replied.replies} {bot} />
    {:else}
      <UserMessage text={item.text} files={item.files} />
    {/if}
  {:else if item.kind === "nudge"}
    <NudgeLine nudge={item.nudge} />
  {:else if item.kind === "turn"}
    <TurnView turn={item} awaited={item.status === "running" ? expected : []} plan={planned} {asked} />
  {:else if item.kind === "warning" && mcpNotice(item.message)}
    <McpLine notice={mcpNotice(item.message)!} />
  {:else}
    <p class="notice" class:error={item.kind === "error"} role="status">
      {item.kind === "error" ? t("failed_turn") : t("warning")} : {visible(item.message)}
    </p>
  {/if}
{:else}
  <EmptyState title={t("ready")} message={t("ready_folder", { bot, folder })}>
    <BotFrame size="xl" {bot}><Avatar {bot} size={36} /></BotFrame>
  </EmptyState>
{/each}
<!-- A goal started from a plan reports with the plan's card, which is confirmed once. -->
{#if view.conversation?.goal_state && ["reported", "stopped", "done"].includes(view.conversation.goal_state.phase) && !(view.conversation.goal_state.from_plan && view.conversation.goal_state.phase === "reported")}
  <GoalCard id={view.id} {bot} goal={view.conversation.goal_state} {running} />
{/if}
{#if running && lastItem?.kind === "user" && !answering}
  <p class="muted row"><Spinner size={12} />{t("thinking_wait", { bot })}</p>
{/if}
{#if undoable}
  <div><Button small busy={undoing} onclick={onundo}>{t("undo")}</Button></div>
{/if}

<style>
  .summary summary {
    min-height: var(--touch);
    cursor: pointer;
    color: var(--text-3);
    font-size: var(--text-xs);
    text-align: center;
  }
  .notice {
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
    overflow-wrap: anywhere;
  }
  .error {
    background: var(--danger-soft);
    color: var(--danger);
  }
</style>
