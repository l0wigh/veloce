<script lang="ts">
  import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
  import { t } from "./messages";

  /** What a provider without a key to paste needs instead. */
  let { provider }: { provider: ProviderInfo } = $props();
</script>

{#if provider.kind === "claude-code"}
  <p>{t("subscription_login")}</p>
  <code class="mono">veloce login claude</code>
  <p class="muted">{t("claude_note")}</p>
{:else if provider.kind === "mistral-vibe"}
  <p>{t("subscription_login")}</p>
  <code class="mono">veloce login mistral-vibe</code>
  <p class="muted">{t("vibe_note")}</p>
{:else if provider.name === "ollama"}
  <p>{t("ollama_note")}</p>
  <code class="mono">ollama pull qwen3</code>
{:else}
  <p>{t("no_key_needed")}</p>
{/if}

<style>
  code {
    display: block;
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    user-select: all;
  }
</style>
