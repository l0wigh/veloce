<script lang="ts">
  import { copyOf } from "../../lib/stores/transcript";
  import { Avatar, Icon } from "../../lib/ui";
  import { lastAction, type Call } from "./calls";
  import { t } from "./messages";
  import { botLabel } from "./tools";

  /** The calls under way, the requests at the top: one line each (the mock-up's `.call-row`). */
  let { calls, onopen }: { calls: Call[]; onopen: (call: Call) => void } = $props();
</script>

<ul>
  {#each calls as call (call.key)}
    <li>
      <button
        type="button"
        aria-label={t("calls_open", { bot: botLabel(call.bot, call.thread) })}
        onclick={() => onopen(call)}
      >
        <span class="left">
          <span class="mini">
            <Avatar bot={copyOf(call.bot)?.bot ?? call.bot} size={12} />
          </span>
          <strong>{botLabel(call.bot, call.thread)}</strong>
          <span class="last">{lastAction(call.turn)}</span>
        </span>
        <span class="right">
          {#if call.waiting}
            <span class="dot" aria-hidden="true"></span>
            <span class="pill waiting">{t("calls_waiting_tag")}</span>
          {:else}
            <span class="pill">{t("status_running")}</span>
          {/if}
          <Icon name="chevron" size={12} />
        </span>
      </button>
    </li>
  {/each}
</ul>

<style>
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li + li {
    border-top: 1px solid var(--line);
  }
  button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    width: 100%;
    min-height: 44px;
    padding: var(--space-2) var(--space-3);
    border: 0;
    background: none;
    color: var(--text-2);
    font: inherit;
    font-size: var(--text-xs);
    text-align: left;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) {
    button:hover {
      background: var(--card-hover);
    }
  }
  .left,
  .right {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }
  .left {
    flex: 1;
  }
  .right {
    flex-shrink: 0;
    color: var(--text-3);
  }
  .mini {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: var(--mini-chip);
    height: var(--mini-chip);
    border: 1px solid var(--line-strong);
    border-radius: 5px;
    background: var(--card);
  }
  strong {
    flex-shrink: 0;
    color: var(--text-1);
    font-weight: 600;
  }
  .last {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dot {
    width: var(--pill-dot);
    height: var(--pill-dot);
    border-radius: var(--radius-pill);
    background: var(--accent-warn);
  }
  .pill {
    padding: 2px 7px;
    border: 1px solid var(--line);
    border-radius: var(--radius-xs);
    background: var(--card);
    color: var(--text-2);
    font-size: var(--text-2xs);
    font-weight: 600;
    white-space: nowrap;
  }
  .pill.waiting {
    border-color: transparent;
    background: var(--accent-warn-soft);
    color: var(--accent-warn);
  }
</style>
