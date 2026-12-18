<script lang="ts">
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import type { Conversation } from "../../lib/proto/Conversation";
  import type { ConversationState } from "../../lib/proto/ConversationState";
  import { session } from "../../lib/stores";
  import { BotFrame, Button, Chip, ListRow, PixelIcon } from "../../lib/ui";
  import { folderName, relativeDate } from "./format";
  import { t } from "./messages";

  let {
    conversation: c,
    state,
    now,
    onrename,
    ondelete,
  }: {
    conversation: Conversation;
    state: ConversationState;
    now: number;
    /** Absent when the server cannot do it. */
    onrename?: () => void;
    ondelete?: () => void;
  } = $props();

  const title = $derived(c.title || t("untitled"));
  const folder = $derived(
    c.folder && c.folder !== session.info?.default_folder
      ? folderName(c.folder)
      : t("default_folder"),
  );
</script>

<ListRow href="/c/{c.id}">
  {#snippet leading()}
    <BotFrame size="lg" bot={c.bot}>
      <Avatar
        bot={c.bot}
        size={28}
        state={state === "permission" ? "permission" : state === "running" ? "stream" : "idle"}
      />
    </BotFrame>
  {/snippet}
  <span class="line">
    <span class="title">{title}</span>
    {#if c.updated_at}<span class="date">{relativeDate(c.updated_at, now)}</span>{/if}
  </span>
  <span class="meta" title={c.folder}>{c.bot} · {folder}</span>
  {#if c.preview}<span class="preview">{c.preview}</span>{/if}
  {#if state !== "idle"}
    <span class="state">
      <Chip tone={state === "permission" ? "accent" : "ok"}>{t(state)}</Chip>
    </span>
  {/if}
  {#snippet trailing()}
    {#if onrename || ondelete}
      <span class="actions">
        {#if onrename}
          <Button icon onclick={onrename} aria-label={t("named", { action: t("rename"), title })} title={t("rename")}>
            <PixelIcon name="edit" />
          </Button>
        {/if}
        {#if ondelete}
          <Button icon onclick={ondelete} aria-label={t("named", { action: t("delete"), title })} title={t("delete")}>
            <PixelIcon name="trash" />
          </Button>
        {/if}
      </span>
    {/if}
  {/snippet}
</ListRow>

<style>
  .line {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
  }
  .title,
  .meta,
  .preview {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .title {
    flex: 1;
    font-weight: 650;
  }
  .date {
    flex-shrink: 0;
    color: var(--text-3);
    font-size: var(--text-xs);
  }
  .meta {
    color: var(--text-3);
    font-size: var(--text-xs);
  }
  .preview {
    color: var(--text-2);
    font-size: var(--text-sm);
  }
  .state {
    margin-top: var(--space-1);
  }
  .actions {
    display: flex;
    flex-direction: column;
    justify-content: center;
    padding-right: var(--space-1);
    gap: var(--space-hair);
  }
  @media (min-width: 800px) {
    .actions {
      flex-direction: row;
      align-items: center;
    }
  }
</style>
