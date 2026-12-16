<script lang="ts">
  import Card from "../../lib/ui/Card.svelte";
  import Icon from "../../lib/ui/Icon.svelte";
  import { installPlatform } from "./logic";
  import { t } from "./messages";

  const platform = installPlatform(
    navigator.userAgent,
    navigator.maxTouchPoints,
    matchMedia("(display-mode: standalone)").matches,
  );
</script>

{#if platform}
  <Card>
    <div class="row hint">
      <Icon name="phone" />
      <div>
        <strong>{t("install_title")}</strong>
        <p class="muted">{t(platform === "ios" ? "install_ios" : "install_android")}</p>
      </div>
    </div>
  </Card>
{/if}

<style>
  .hint {
    flex-wrap: nowrap;
    align-items: flex-start;
    gap: var(--v-space-3);
  }
</style>
