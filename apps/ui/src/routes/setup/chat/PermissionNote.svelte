<script lang="ts">
  // Beside the first request of the first conversation. It neither takes the
  // focus nor answers anything.
  import { Button } from "../../../lib/ui";
  import { botLabel } from "../../chat/tools";
  import { flow } from "../flow.svelte";
  import { t } from "./messages";

  let { bot }: { bot: string } = $props();
</script>

<div class="note" role="status">
  <div class="text">
    <strong>{t("permission_title")}</strong>
    <p>{t("permission", { bot: botLabel(bot) })}</p>
  </div>
  <Button small onclick={() => flow.set({ permissionSeen: true })}>{t("understood")}</Button>
</div>

<style>
  .note {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-3);
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
    font-size: var(--text-sm);
  }
  .text {
    flex: 1 1 220px;
    min-width: 0;
  }
  p {
    margin: 0;
  }
</style>
