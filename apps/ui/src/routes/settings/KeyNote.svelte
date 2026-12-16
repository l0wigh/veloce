<script lang="ts">
  import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
  import { t } from "./messages";

  /** What a provider without a key to paste needs instead. */
  let { provider }: { provider: ProviderInfo } = $props();
</script>

{#if provider.kind === "claude-code"}
  <p>{t("claude_login")}</p>
  <code class="mono">veloce login claude</code>
  <p class="muted">{t("claude_note")}</p>
{:else if provider.name === "ollama"}
  <p>{t("ollama_note")}</p>
  <code class="mono">ollama pull qwen3</code>
{:else}
  <p>{t("no_key_needed")}</p>
{/if}

<style>
  code {
    display: block;
    padding: var(--v-space-3);
    border-radius: var(--v-radius-sm);
    background: var(--v-surface-2);
    user-select: all;
  }
</style>
