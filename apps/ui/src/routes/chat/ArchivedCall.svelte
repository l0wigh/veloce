<script lang="ts">
  import type { Snippet } from "svelte";
  import { copyOf, type Turn } from "../../lib/stores/transcript";
  import { Avatar, BotFrame, Icon } from "../../lib/ui";
  import { lastAction } from "./calls";
  import { t } from "./messages";
  import { botLabel } from "./tools";

  /**
   * A call to another bot that is over, kept in the thread: folded on one line
   * (its last action, cut short), whole when opened.
   */
  let { turn, children }: { turn: Turn; children: Snippet } = $props();
</script>

<details class="archived">
  <summary>
    <BotFrame size="xs"><Avatar bot={copyOf(turn.bot)?.bot ?? turn.bot} size={14} /></BotFrame>
    <strong>{copyOf(turn.bot) ? botLabel(turn.bot) : t("consulted", { bot: turn.bot })}</strong>
    <span class="last">{lastAction(turn)}</span>
    <span class="chevron"><Icon name="chevron" size={14} /></span>
  </summary>
  <div class="whole">{@render children()}</div>
</details>

<style>
  .archived {
    min-width: 0;
  }
  summary {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--touch-sm);
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface-1);
    color: var(--text-2);
    font-size: var(--text-sm);
    list-style: none;
    cursor: pointer;
  }
  summary::-webkit-details-marker {
    display: none;
  }
  summary:hover {
    background: var(--surface-2);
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
  .chevron {
    display: flex;
    flex-shrink: 0;
    transition: transform var(--dur-panel);
  }
  details[open] .chevron {
    transform: rotate(90deg);
  }
  .whole {
    margin-top: var(--space-2);
  }
  @media (max-width: 799px), (pointer: coarse) {
    summary {
      min-height: var(--touch);
    }
  }
</style>
