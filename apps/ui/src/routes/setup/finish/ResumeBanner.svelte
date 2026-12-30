<script lang="ts">
  import { bots, session } from "../../../lib/stores";
  import { Button, Notice } from "../../../lib/ui";
  import { flow } from "../flow.svelte";
  import { hasNoBot, unfinished } from "./logic";
  import { t } from "./messages";
</script>

{#if unfinished(flow.saved.status) && hasNoBot(bots) && session.can("bot.create")}
  <Notice role="status">
    {t("reminder")}
    {#snippet action()}
      <Button small onclick={() => flow.go(flow.saved.step)}>{t("resume")}</Button>
    {/snippet}
  </Notice>
{/if}
