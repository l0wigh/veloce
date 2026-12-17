<script lang="ts">
  import { Icon, Markdown } from "../../lib/ui";
  import Disclosure from "./Disclosure.svelte";
  import { t } from "./messages";

  /**
   * The reasoning of a reply, on a pill. It never says the level chosen. The
   * duration is not known here (the server does not send it): the pill says
   * only "Thinking".
   */
  let { text, live = false }: { text: string; live?: boolean } = $props();
</script>

<Disclosure>
  {#snippet summary()}
    <Icon name="sparkles" size={14} />
    {#if live}
      <span class="live">{t("thinking_live")}</span>
    {:else}
      {t("thinking")}
    {/if}
  {/snippet}
  <Markdown source={text} />
</Disclosure>

<style>
  @media (prefers-reduced-motion: no-preference) {
    :root:not([data-motion="reduced"]) .live {
      background: linear-gradient(90deg, var(--text-2) 30%, var(--text-1) 50%, var(--text-2) 70%)
        0 0 / 200% 100%;
      background-clip: text;
      -webkit-background-clip: text;
      color: transparent;
      animation: shimmer 1.8s linear infinite;
    }
  }
  @keyframes shimmer {
    from {
      background-position: 100% 0;
    }
    to {
      background-position: -100% 0;
    }
  }
</style>
