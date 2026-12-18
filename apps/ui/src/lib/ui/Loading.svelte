<script lang="ts">
  import { session } from "../stores";
  import EmptyState from "./EmptyState.svelte";
  import Spinner from "./Spinner.svelte";
  import { t } from "./messages";

  // What a page shows while its data has not come: a spinner, or, when the
  // connection to the server is down, the reason why it takes so long.
  let { size = 28 }: { size?: number } = $props();
</script>

{#if session.status === "open"}
  <div class="center"><Spinner {size} label={t("loading")} /></div>
{:else}
  <EmptyState title={t("offline_title")} message={t("offline_message")} />
{/if}

<style>
  .center {
    display: flex;
    justify-content: center;
    padding: var(--space-6);
  }
</style>
