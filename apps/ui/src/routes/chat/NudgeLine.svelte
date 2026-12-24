<script lang="ts">
  import type { Nudge } from "../../lib/proto/Nudge";
  import { Icon } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import { nudgeParts } from "./goals";
  import { t } from "./messages";

  /**
   * What starts a turn of a goal: a thin neutral line between two turns, not a
   * message of the human. Spent and time only show if limits were set. Below,
   * what the reviewer found missing: words of a model, shown as plain text.
   */
  let { nudge }: { nudge: Nudge } = $props();
  const parts = $derived(nudgeParts(nudge));
</script>

<div class="wrap">
  <div class="nudge" role="separator" data-nudge>
    <span>
      <Icon name="loop" size={12} />
      {[t("goal_nudge", { n: parts.turn.n, max: parts.turn.max }), ...parts.extra].join(" · ")}
    </span>
  </div>
  {#if parts.reason}<p class="reason" data-nudge-reason>{visible(parts.reason)}</p>{/if}
</div>

<style>
  .wrap {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }
  .reason {
    color: var(--text-2);
    font-size: var(--text-xs);
    line-height: 1.45;
    text-align: center;
    overflow-wrap: anywhere;
  }
  .nudge {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--text-3);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
  }
  .nudge::before,
  .nudge::after {
    content: "";
    flex: 1;
    height: 1px;
    background: var(--border);
  }
  span {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    white-space: nowrap;
  }
</style>
