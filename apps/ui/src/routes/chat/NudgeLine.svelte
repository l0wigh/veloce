<script lang="ts">
  import type { Nudge } from "../../lib/proto/Nudge";
  import { Icon } from "../../lib/ui";
  import { nudgeParts } from "./goals";
  import { t } from "./messages";

  /**
   * What starts a turn of a goal: a thin neutral line between two turns, not a
   * message of the human. Spent and time only show if limits were set.
   */
  let { nudge }: { nudge: Nudge } = $props();
  const parts = $derived(nudgeParts(nudge));
</script>

<div class="nudge" role="separator" data-nudge>
  <span>
    <Icon name="loop" size={12} />
    {[t("goal_nudge", { n: parts.turn.n, max: parts.turn.max }), ...parts.extra].join(" · ")}
  </span>
</div>

<style>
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
