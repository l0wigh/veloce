<script lang="ts">
  import type { Snippet } from "svelte";
  import type { Appearance } from "../proto/Appearance";
  import { defaultLook } from "../avatar/look";
  import { bots } from "../stores";

  // The mini-LCD around a bot's companion: tinted with the bot's color.
  let {
    size = "md",
    bot,
    look,
    children,
  }: {
    size?: "xs" | "sm" | "md" | "lg" | "xl";
    bot?: string;
    /** A drawing not saved yet. */
    look?: Appearance;
    children: Snippet;
  } = $props();

  const tint = $derived(look?.body ?? (bot ? (bots.looks[bot] ?? defaultLook(bot)).body : undefined));
</script>

<span class="bot-frame {size}" style:--tint={tint}>{@render children()}</span>

<style>
  .bot-frame {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: var(--frame-md);
    height: var(--frame-md);
    border-radius: var(--frame-radius-md);
    background: color-mix(in srgb, var(--tint, transparent) var(--frame-tint), var(--surface-1));
    border: 1px solid var(--border);
  }
  .xs {
    width: var(--frame-xs);
    height: var(--frame-xs);
    border-radius: var(--frame-radius-xs);
  }
  .sm {
    width: var(--frame-sm);
    height: var(--frame-sm);
    border-radius: var(--frame-radius-sm);
  }
  .lg {
    width: var(--frame-lg);
    height: var(--frame-lg);
    border-radius: var(--frame-radius-lg);
  }
  .xl {
    width: var(--frame-xl);
    height: var(--frame-xl);
    border-radius: var(--frame-radius-lg);
  }
</style>
