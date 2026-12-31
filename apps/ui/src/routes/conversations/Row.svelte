<script lang="ts">
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import type { Conversation } from "../../lib/proto/Conversation";
  import type { ConversationState } from "../../lib/proto/ConversationState";
  import { router } from "../../lib/router/router.svelte";
  import { session } from "../../lib/stores";
  import { BotFrame, Button, Icon } from "../../lib/ui";
  import Tag from "../overview/Tag.svelte";
  import { folderName, placeOf, relativeDate } from "./format";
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

  const WHY: Record<string, "goal_why_waiting" | "goal_why_plan" | "goal_why_copilot" | "goal_why_subscription" | "goal_why_restart" | undefined> = {
    waiting: "goal_why_waiting",
    plan: "goal_why_plan",
    copilot: "goal_why_copilot",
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
  const place = $derived(placeOf(c.folder, session.info?.default_folder));
  const folder = $derived(place ? folderName(place) : t("default_folder"));
</script>

<li>
  <a href="/c/{c.id}" onclick={router.follow}>
    <BotFrame size="md" bot={c.bot}>
      <Avatar
        bot={c.bot}
        size={24}
        state={state === "permission" ? "permission" : state === "running" ? "stream" : "idle"}
      />
    </BotFrame>
    <span class="text">
      <span class="line">
        {#if c.unread}<i class="unread" role="img" aria-label={t("unread")} title={t("unread")}></i>{/if}
        <span class="title">{title}</span>
        {#if c.updated_at}<span class="date">{relativeDate(c.updated_at, now)}</span>{/if}
      </span>
      <span class="under">
        <span class="meta" title={c.folder}>{c.bot} · {folder}</span>
        {#if awaiting}
          <Tag tone="work">{t("awaiting")}</Tag>
        {:else if running}
          <Tag tone="work">{t("goal_running")}</Tag>
        {:else if paused}
          <Tag>{t("goal_paused")}</Tag>
        {:else if state !== "idle"}
          <Tag tone={state === "permission" ? "warn" : "work"}>{t(state)}</Tag>
        {/if}
      </span>
      {#if awaiting}
        <span class="preview asking">{t("asks", { bot: c.bot })}</span>
      {:else if goal && running}
        <span class="preview">{t("goal_turn", { n: goal.turn, max: goal.max_turns })}{c.preview ? ` · ${c.preview}` : ""}</span>
      {:else if why}
        <span class="preview">{t("goal_paused_why", { why: t(why) })}</span>
      {:else if c.preview}
        <span class="preview">{c.preview}</span>
      {/if}
    </span>
  </a>
  {#if onrename || ondelete}
    <span class="actions">
      {#if onrename}
        <Button icon onclick={onrename} aria-label={t("named", { action: t("rename"), title })} title={t("rename")}>
          <Icon name="edit" />
        </Button>
      {/if}
      {#if ondelete}
        <Button icon onclick={ondelete} aria-label={t("named", { action: t("delete"), title })} title={t("delete")}>
          <Icon name="trash" />
        </Button>
      {/if}
    </span>
  {/if}
</li>

<style>
  li {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    border-bottom: var(--hairline) solid var(--border);
  }
  a {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 10px;
    min-width: 0;
    min-height: 56px;
    padding: 10px 0;
    color: inherit;
    text-decoration: none;
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .line,
  .under {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }
  .title,
  .meta,
  .preview {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .title {
    flex: 1;
    font-size: var(--text-md);
    font-weight: 600;
  }
  /* Unread, not urgent. */
  .unread {
    flex-shrink: 0;
    width: 7px;
    height: 7px;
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
  /* Apart enough for the invisible 40px tap areas not to overlap. */
  .actions {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    gap: 10px;
    padding: 6px 6px;
  }
  @media (min-width: 800px) {
    .actions {
      flex-direction: row;
    }
  }
  /* With a mouse they show on the row pointed at, or reached with the keyboard. */
  @media (hover: hover) and (pointer: fine) {
    li:hover .title {
      color: var(--accent-text);
    }
    .actions {
      opacity: 0;
      transition: opacity var(--dur-fast) ease;
    }
    li:hover .actions,
    li:focus-within .actions {
      opacity: 1;
    }
  }
</style>
