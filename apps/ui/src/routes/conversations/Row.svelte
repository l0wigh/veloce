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

  const WHY: Record<string, "goal_why_waiting" | "goal_why_plan" | "goal_why_subscription" | "goal_why_restart" | undefined> = {
    waiting: "goal_why_waiting",
    plan: "goal_why_plan",
    subscription: "goal_why_subscription",
    restart: "goal_why_restart",
  };
  const title = $derived(c.title || t("untitled"));
  /** Questions wait: after a turn under way or a request for permission, which come first. */
  const awaiting = $derived(!!c.awaiting_answer && state === "idle");
  /** A goal that runs or is paused gives way to questions and to a request for permission. */
  const aside = $derived(!awaiting && state !== "permission");
  const goal = $derived(aside ? c.goal_state : undefined);
  const running = $derived(goal?.phase === "running");
  const paused = $derived(goal?.phase === "paused");
  /** Why it is paused; the reason may come after the phase, with the next list. */
  const why = $derived(paused ? WHY[goal?.reason ?? ""] : undefined);
  const folder = $derived(
    c.folder && c.folder !== session.info?.default_folder
      ? folderName(c.folder)
      : t("default_folder"),
  );
</script>

<ListRow href="/c/{c.id}" accent={awaiting || running}>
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
    {#if c.unread}<i class="unread" role="img" aria-label={t("unread")} title={t("unread")}></i>{/if}
    <span class="title">{title}</span>
    {#if c.updated_at}<span class="date">{relativeDate(c.updated_at, now)}</span>{/if}
  </span>
  <span class="meta" title={c.folder}>{c.bot} · {folder}</span>
  {#if awaiting}
    <span class="preview asking">{t("asks", { bot: c.bot })}</span>
  {:else if goal && running}
    <span class="preview">{t("goal_turn", { n: goal.turn, max: goal.max_turns })}{c.preview ? ` · ${c.preview}` : ""}</span>
  {:else if why}
    <span class="preview">{t("goal_paused_why", { why: t(why) })}</span>
  {:else if c.preview}
    <span class="preview">{c.preview}</span>
  {/if}
  {#if awaiting}
    <span class="state"><Chip tone="ok">{t("awaiting")}</Chip></span>
  {:else if running}
    <span class="state"><Chip tone="ok">{t("goal_running")}</Chip></span>
  {:else if paused}
    <span class="state"><Chip>{t("goal_paused")}</Chip></span>
  {:else if state !== "idle"}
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
  /* A small square-ish dot, as the marks of the sidebar: unread, not urgent. */
  .unread {
    align-self: center;
    flex-shrink: 0;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--accent);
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
  .asking {
    color: var(--text-1);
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
