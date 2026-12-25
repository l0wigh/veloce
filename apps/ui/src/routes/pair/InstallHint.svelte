<script lang="ts">
  import Card from "../../lib/ui/Card.svelte";
  import Icon from "../../lib/ui/Icon.svelte";
  import { installPlatform } from "./logic";
  import { t } from "./messages";

  /** Without a card of its own, at the bottom of another one. */
  let { plain = false }: { plain?: boolean } = $props();

  const platform = installPlatform(
    navigator.userAgent,
    navigator.maxTouchPoints,
    matchMedia("(display-mode: standalone)").matches,
  );
</script>

{#snippet hint()}
  <div class="hint">
    <Icon name="phone" />
    <div>
      <strong>{t("install_title")}</strong>
      <p class="muted">{t(platform === "ios" ? "install_ios" : "install_android")}</p>
    </div>
  </div>
{/snippet}

{#if platform && plain}
  <div class="plain">{@render hint()}</div>
{:else if platform}
  <Card>{@render hint()}</Card>
{/if}

<style>
  .hint {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    font-size: var(--text-sm);
  }
  .plain {
    padding-top: var(--space-3);
    border-top: 1px solid var(--border);
  }
  strong {
    font-weight: 600;
  }
</style>
