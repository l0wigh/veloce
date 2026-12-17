<script lang="ts">
  import { copyOf } from "../../lib/stores/transcript";
  import { Avatar, BotFrame, Icon } from "../../lib/ui";
  import { lastAction, type Call } from "./calls";
  import { t } from "./messages";
  import { botLabel } from "./tools";

  /** The calls under way, the requests at the top: one line each. */
  let { calls, onopen }: { calls: Call[]; onopen: (call: Call) => void } = $props();
</script>

<ul>
  {#each calls as call (call.key)}
    <li>
      <button
        type="button"
        class:waiting={call.waiting}
        aria-label={t("calls_open", { bot: botLabel(call.bot) })}
        onclick={() => onopen(call)}
      >
        <BotFrame size="sm">
          <Avatar bot={copyOf(call.bot)?.bot ?? call.bot} size={18} />
        </BotFrame>
        <span class="name">{botLabel(call.bot)}</span>
        {#if call.waiting}<span class="tag">{t("calls_waiting_tag")}</span>{/if}
        <span class="last">{lastAction(call.turn)}</span>
        <Icon name="chevron" size={14} />
      </button>
    </li>
  {/each}
</ul>

<style>
  ul {
    margin: 0;
    padding: var(--space-1);
    overflow-y: auto;
    list-style: none;
  }
  button {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    min-height: var(--touch);
    padding: 0 var(--space-3);
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-2);
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }
  button:hover {
    background: var(--surface-3);
  }
  .name {
    flex-shrink: 0;
    color: var(--text-1);
    font-weight: 600;
  }
  .tag {
    flex-shrink: 0;
    padding: 0 var(--space-2);
    border-radius: var(--radius-pill);
    background: var(--accent-warn-soft);
    color: var(--accent-warn);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  .last {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
