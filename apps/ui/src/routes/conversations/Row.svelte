<script lang="ts">
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import type { Conversation } from "../../lib/proto/Conversation";
  import type { ConversationState } from "../../lib/proto/ConversationState";
  import { router } from "../../lib/router/router.svelte";
  import { session } from "../../lib/stores";
  import { Chip, Icon } from "../../lib/ui";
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

<li>
  <a href="/c/{c.id}" onclick={router.follow}>
    <Avatar
      bot={c.bot}
      size={32}
      state={state === "permission" ? "permission" : state === "running" ? "stream" : "idle"}
    />
    <span class="text">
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
    </span>
  </a>
  {#if onrename || ondelete}
    <span class="actions">
      {#if onrename}
        <button type="button" onclick={onrename} aria-label={t("named", { action: t("rename"), title })} title={t("rename")}>
          <Icon name="edit" />
        </button>
      {/if}
      {#if ondelete}
        <button type="button" onclick={ondelete} aria-label={t("named", { action: t("delete"), title })} title={t("delete")}>
          <Icon name="trash" />
        </button>
      {/if}
    </span>
  {/if}
</li>

<style>
  li {
    display: flex;
    align-items: stretch;
    background: var(--v-glass);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-md);
  }
  li:hover {
    border-color: var(--v-border-strong);
  }
  a {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--v-space-3);
    min-width: 0;
    padding: var(--v-space-3);
    border-radius: var(--v-radius-md);
    color: inherit;
    text-decoration: none;
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .line {
    display: flex;
    align-items: baseline;
    gap: var(--v-space-2);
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
    color: var(--v-subtle);
    font-size: var(--v-text-xs);
  }
  .meta {
    color: var(--v-subtle);
    font-size: var(--v-text-xs);
  }
  .preview {
    color: var(--v-muted);
    font-size: var(--v-text-sm);
  }
  .state {
    margin-top: var(--v-space-1);
  }
  .actions {
    display: flex;
    flex-direction: column;
    justify-content: center;
    padding-right: var(--v-space-1);
  }
  button {
    display: grid;
    place-items: center;
    width: var(--v-touch);
    height: var(--v-touch);
    border: 0;
    border-radius: var(--v-radius-sm);
    background: none;
    color: var(--v-subtle);
    cursor: pointer;
  }
  button:hover {
    background: var(--v-surface-2);
    color: var(--v-ink);
  }
  @media (min-width: 800px) {
    .actions {
      flex-direction: row;
      align-items: center;
    }
  }
</style>
