<script lang="ts">
  // Stub: the "chat" track replaces this folder.
  import Page from "../../lib/ui/Page.svelte";
  import { t } from "./messages";

  let { params }: { params: { id: string } } = $props();
</script>

<Page title={t("title")} back="/">
  <p class="muted">{t("soon")} #{params.id}</p>
</Page>
