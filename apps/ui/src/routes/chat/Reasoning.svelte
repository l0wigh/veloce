<script lang="ts">
  import { Icon, Markdown } from "../../lib/ui";
  import Disclosure from "./Disclosure.svelte";
  import { lasted } from "./format";
  import { t } from "./messages";

  /**
   * The reasoning of a reply, on a box: "Thinking · 2.4 s", or "Thinking" while
   * it goes on or when the time is not known (an old conversation: the server
   * does not send it). Never the level that was chosen.
   */
  let { text, ms, live = false }: { text: string; ms?: number; live?: boolean } = $props();

  const label = $derived(
    live ? t("thinking_live") : ms !== undefined && ms >= 100 ? t("thinking_for", { what: t("thinking"), time: lasted(ms) }) : t("thinking"),
  );
</script>

<Disclosure rail>
  {#snippet summary()}
    <Icon name="clock" size={13} />
    <span class="label" class:live>{label}</span>
  {/snippet}
  <Markdown source={text} />
</Disclosure>

<style>
  .label {
    font-variant-numeric: tabular-nums;
  }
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
