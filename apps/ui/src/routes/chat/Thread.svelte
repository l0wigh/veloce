<script lang="ts">
  import type { ChatView } from "../../lib/stores/chats.svelte";
  import type { Awaited } from "../../lib/stores/transcript";
  import { Avatar, Button, EmptyState, Markdown, Spinner } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import { t } from "./messages";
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

  const lastItem = $derived(view.items.at(-1));
  const answering = $derived(
    view.items.some((i) => i.kind === "turn" && i.status === "running"),
  );
</script>

{#if bot}<p class="where muted mono">{bot} · {folder}</p>{/if}
{#if view.summary}
  <details class="summary">
    <summary>{t("summarized")}</summary>
    <Markdown source={view.summary} />
  </details>
{/if}
{#each view.items as item (item.key)}
  {#if item.kind === "user"}
    <UserMessage text={item.text} files={item.files} />
  {:else if item.kind === "turn"}
    <TurnView turn={item} awaited={item.status === "running" ? expected : []} />
  {:else}
    <p class="notice" class:error={item.kind === "error"} role="status">
      {item.kind === "error" ? t("failed_turn") : t("warning")} : {visible(item.message)}
    </p>
  {/if}
{:else}
  <EmptyState title={t("ready")} message={t("ready_folder", { bot, folder })}>
    <Avatar {bot} size={56} />
  </EmptyState>
{/each}
{#if running && lastItem?.kind === "user" && !answering}
  <p class="muted row"><Spinner size={12} />{t("thinking_wait", { bot })}</p>
{/if}
{#if undoable}
  <div><Button small busy={undoing} onclick={onundo}>{t("undo")}</Button></div>
{/if}

<style>
  .where {
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
    text-align: center;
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
