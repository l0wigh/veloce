<script lang="ts">
  import { tick } from "svelte";
  import type { GoalState } from "../../lib/proto/GoalState";
  import type { ChatView } from "../../lib/stores/chats.svelte";
  import type { Awaited } from "../../lib/stores/transcript";
  import { Avatar, BotFrame, Button, EmptyState, ImageViewer, Markdown, Spinner } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import FailedStart from "../setup/chat/FailedStart.svelte";
  import { explains, failure, untouched } from "../setup/chat/first";
  import FirstWords from "../setup/chat/FirstWords.svelte";
  import PermissionNote from "../setup/chat/PermissionNote.svelte";
  import { flow } from "../setup/flow.svelte";
  import { t } from "./messages";
  import AnswerCard from "./AnswerCard.svelte";
  import GoalCard from "./GoalCard.svelte";
  import McpLine from "./McpLine.svelte";
  import { mcpNotice } from "./mcpNotice";
  import NudgeLine from "./NudgeLine.svelte";
  import { galleryOf, giveFocusBack, provideGallery } from "./gallery";
  import { cardAfter, confirmsPlan, hasCard } from "./goals";
  import { cards } from "./plans";
  import { series } from "./questions";
  import { artifacts } from "./shown";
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
    waiting,
    onsent,
  }: {
    view: ChatView;
    bot: string;
    folder: string;
    running: boolean;
    expected: Awaited[];
    undoable: boolean;
    undoing: boolean;
    onundo: () => void;
    /** A request of this conversation waits for the user. */
    waiting: boolean;
    onsent: () => void;
  } = $props();

  // The first conversation of the assistant; any other pays this comparison only.
  const first = $derived(view.id === flow.saved.conversation);
  const failed = $derived(first ? failure(view) : null);

  const planned = $derived({
    id: view.id,
    cards: cards(view.items, view.conversation?.plan_state, confirmsPlan(view.conversation?.goal_state)),
    running,
  });
  const asked = $derived({ id: view.id, series: series(view), running });
  const shownPages = $derived(artifacts(view.items));
  // The viewer of the images, one for the whole thread: it moves from one to the next.
  const images = $derived(galleryOf(view.items));
  let viewing = $state<string | null>(null);
  let opener: HTMLElement | undefined;
  provideGallery({
    open(id, from) {
      opener = from;
      viewing = id;
    },
  });
  const goal = $derived(hasCard(view.conversation?.goal_state) ? view.conversation?.goal_state : undefined);
  const cardIndex = $derived(goal ? cardAfter(view.items, goal) : -1);
  const lastItem = $derived(view.items.at(-1));
  const answering = $derived(
    view.items.some((i) => i.kind === "turn" && i.status === "running"),
  );
</script>

<!-- The end of a goal takes its place in the thread, after its last turn. For a
  goal started from a plan, it confirms both; the report stays in the plan's card. -->
{#snippet end(goal: GoalState)}
  <GoalCard
    id={view.id}
    {bot}
    {goal}
    {running}
  />
{/snippet}

{#if view.summary}
  <details class="summary">
    <summary>{t("summarized")}</summary>
    <Markdown source={view.summary} />
  </details>
{/if}
{#if goal && cardIndex < 0}{@render end(goal)}{/if}
{#each view.items as item, index (item.key)}
  <!-- Messages are told apart by a filet; the line of a goal is one already. -->
  <div class="message" class:bare={item.kind === "nudge"}>
    {#if item.kind === "user"}
      {@const answers = item.replied ? view.questions?.[item.replied.callId] : undefined}
      {#if item.replied && answers}
        <AnswerCard questions={answers} replies={item.replied.replies} {bot} />
      {:else}
        <UserMessage text={item.text} files={item.files} spoken={item.spoken} />
      {/if}
    {:else if item.kind === "nudge"}
      <NudgeLine nudge={item.nudge} />
    {:else if item.kind === "turn"}
      <TurnView turn={item} awaited={item.status === "running" ? expected : []} plan={planned} {asked} artifacts={shownPages} />
    {:else if item.kind === "warning" && mcpNotice(item.message)}
      <McpLine notice={mcpNotice(item.message)!} />
    {:else}
      <p class="notice" class:error={item.kind === "error"} role="status">
        {item.kind === "error" ? t("failed_turn") : t("warning")} : {visible(item.message)}
      </p>
    {/if}
    {#if goal && index === cardIndex}{@render end(goal)}{/if}
  </div>
{:else}
  {#if first && untouched(view)}
    <FirstWords id={view.id} {bot} {onsent} />
  {:else}
    <EmptyState title={t("ready")} message={t("ready_folder", { bot, folder })}>
      <BotFrame size="xl" {bot}><Avatar {bot} size={36} /></BotFrame>
    </EmptyState>
  {/if}
{/each}
{#if failed}
  <FailedStart id={view.id} {bot} model={view.conversation?.model ?? undefined} {failed} {onsent} />
{/if}
{#if waiting && explains(flow.saved, view.id)}
  <PermissionNote {bot} />
{/if}
{#if viewing}
  <ImageViewer
    {images}
    start={viewing}
    onclose={(shown) => {
      viewing = null;
      // Nothing behind a modal dialog takes the focus: wait until it is gone.
      void tick().then(() => giveFocusBack(shown, opener));
    }}
  />
{/if}
{#if running && lastItem?.kind === "user" && !answering}
  <p class="muted row"><Spinner size={12} />{t("thinking_wait", { bot })}</p>
{/if}
{#if undoable}
  <div><Button small busy={undoing} onclick={onundo}>{t("undo")}</Button></div>
{/if}

<style>
  .message {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  .message:not(.bare) + :global(.message:not(.bare)) {
    padding-top: 4px;
    border-top: 1px solid var(--border);
  }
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
