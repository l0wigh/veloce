<script lang="ts">
  import type { Snippet } from "svelte";
  import { Page } from "../../lib/ui";
  import SettingsNav from "./SettingsNav.svelte";

  // A category of the settings: the others on its left on a wide screen, a way
  // back to their list on a phone.
  let { title, children }: { title: string; children: Snippet } = $props();
</script>

<div class="wide">
  <Page {title} back="/settings" backOnDesktop={false}>
    <div class="split">
      <SettingsNav />
      <div class="content">{@render children()}</div>
    </div>
  </Page>
</div>

<style>
  /* No box of its own: it only widens the column of the page. */
  .wide {
    --column-width: 860px;
    display: contents;
  }
  .split {
    display: flex;
    align-items: flex-start;
    gap: 24px;
  }
  .content {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: var(--space-4);
    min-width: 0;
  }
</style>
