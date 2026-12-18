<script lang="ts">
  import { Icon, Markdown } from "../../lib/ui";
  import Disclosure from "./Disclosure.svelte";
  import { t } from "./messages";

  /** The reasoning of a reply, on a box: "Thinking" (or "Thinking…" while it goes on). Neither time nor level. */
  let { text, live = false }: { text: string; live?: boolean } = $props();

  const label = $derived(live ? t("thinking_live") : t("thinking"));
</script>

<Disclosure rail>
  {#snippet summary()}
    <Icon name="clock" size={13} />
    <span class="label" class:live>{label}</span>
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
