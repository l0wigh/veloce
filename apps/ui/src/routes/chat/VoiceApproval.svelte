<script lang="ts">
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import type { Pending } from "../../lib/stores/chats.svelte";
  import { t } from "./voiceMessages";

  // A permission asked during a call. It never takes the focus: a key pressed
  // for something else must not accept.
  let {
    request,
    more,
    onanswer,
    onlook,
  }: {
    request: Pending;
    /** How many others wait. */
    more: number;
    onanswer: (allow: boolean) => void;
    /** Shows the request in the thread. */
    onlook: () => void;
  } = $props();

  // All of what would run: the command itself, else every argument.
  const shown = $derived.by(() => {
    const args = request.args;
    if (args && typeof args === "object" && !Array.isArray(args)) {
      const keys = Object.keys(args);
      if (keys.length === 1 && typeof args.command === "string") return args.command;
    }
    return JSON.stringify(args, null, 2);
  });
</script>

<div class="dock" role="group" aria-label={t("approval")}>
  <div class="head">
    <div class="who">
      <Avatar bot={request.bot} size={24} />
      <strong>{t("wants", { bot: request.bot, tool: request.name })}</strong>
    </div>
    <span class="tag">{t("required")}</span>
  </div>
  <pre>{shown}</pre>
  {#if request.reason}<p>{request.reason}</p>{/if}
  <div class="foot">
    <p>
      {t("approval_help")}
      {#if more > 0}<span>{t("more", { n: more })}</span>{/if}
    </p>
    <div class="actions">
      <button type="button" onclick={onlook}>{t("look")}</button>
      <button type="button" class="deny" onclick={() => onanswer(false)}>{t("deny")}</button>
      <button type="button" class="allow" onclick={() => onanswer(true)}>{t("allow")}</button>
    </div>
  </div>
</div>

<style>
  .dock {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 100%;
    min-width: 0;
    padding: 12px 14px;
    border: 1.5px solid var(--accent-warn);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .head,
  .foot,
  .who,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .head,
  .foot {
    justify-content: space-between;
  }
  .who {
    flex-wrap: nowrap;
    min-width: 0;
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .tag {
    padding: 2px 8px;
    border: 1px solid var(--warn-border);
    border-radius: var(--radius-sm);
    background: var(--accent-warn-soft);
    color: var(--warn-text);
    font-size: var(--text-2xs);
    font-weight: 500;
  }
  pre {
    max-height: 30dvh;
    margin: 0;
    padding: 8px 10px;
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    font-family: var(--font-mono);
    font-size: var(--text-code);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  p {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  button {
    min-height: var(--touch);
    padding: 0 13px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-sm);
    font-weight: 500;
    cursor: pointer;
  }
  .deny {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  .allow {
    border-color: var(--accent-fill);
    background: var(--accent-fill);
    color: var(--on-accent);
  }
  @media (max-width: 640px) {
    button {
      min-height: 44px;
    }
  }
</style>
