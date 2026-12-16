<script lang="ts">
  // Stub: the "bots" track replaces this folder.
  import Page from "../../lib/ui/Page.svelte";
  import { t } from "./messages";

  /** No name: a new bot. */
  let { params }: { params: { name?: string } } = $props();
</script>

<Page title={t("editor_title")} back="/bots">
  <p class="muted">{t("soon")} {params.name}</p>
</Page>
