<script lang="ts">
  import { bots } from "../stores";
  import { copyOf } from "../stores/transcript";
  import { defaultLook, moodOf, paths, type AvatarState } from "./look";
  import type { Appearance } from "../proto/Appearance";
  import { crisp, screen, snap } from "../ui/pixels.svelte";

  // A bot's pixel companion: its drawing if it has one, else the one its name
  // gives. `look` shows a drawing that is not saved yet.
  let {
    bot,
    state = "idle",
    size = 28,
    look,
  }: { bot: string; state?: AvatarState; size?: number; look?: Appearance } = $props();

  // A subagent ("athena#1") is a copy of its bot: it has its look.
  const name = $derived(copyOf(bot)?.bot ?? bot);
  const shown = $derived(look ?? bots.looks[name] ?? defaultLook(name));
  const d = $derived(paths(shown));
  const mood = $derived(moodOf(state));
  // Whole device pixels per cell, at this zoom and on this screen.
  // Never larger than asked: inside a frame it keeps its margin.
  const px = $derived(crisp(size, 12, screen.ratio, 1));
</script>

<!-- Decorative: the bot's name is always written next to it. -->
<span class="companion {mood}" aria-hidden="true" data-mood={mood}>
  <svg use:snap width={px} height={px} viewBox="0 0 12 12" shape-rendering="crispEdges" class="pixel">
    <path class="body" d={d["1"]} fill={shown.body} />
    <path class="accent" d={d["2"]} fill={shown.accent} />
    <path class="eyes" d={d["3"]} fill={mood === "error" ? "var(--danger)" : shown.eyes} />
  </svg>
</span>

<style>
  .companion {
    display: inline-flex;
    flex-shrink: 0;
  }
  svg {
    display: block;
    overflow: visible;
  }
  .eyes {
    transform-box: view-box;
  }

  /* Calm, a few seconds each. Only the eyes move, by whole cells (1px is one
     cell in the drawing), and they jump: no blur between two pixels.
     Stopped by the system preference and by "No animation". */
  @keyframes rest {
    0%, 96%, 98% { opacity: 1; }
    97% { opacity: 0; }
  }
  @keyframes work {
    0%, 30% { transform: translateX(1px); }
    35%, 65% { transform: translateX(0); }
    70%, 100% { transform: translateX(1px); }
  }
  @keyframes wait {
    0%, 86%, 92% { opacity: 1; }
    88% { opacity: 0; }
  }
  @keyframes error {
    0%, 90%, 100% { transform: translateX(0); }
    93% { transform: translateX(-1px); }
    96% { transform: translateX(1px); }
  }
  /* Without motion the state still reads: the eyes look aside at work, up when waiting. */
  .work .eyes {
    transform: translateX(1px);
  }
  .wait .eyes {
    transform: translateY(-1px);
  }
  .rest .eyes {
    animation: rest 4.2s steps(1, end) infinite;
  }
  .work .eyes {
    animation: work 3.2s steps(1, end) infinite;
  }
  .wait .eyes {
    animation: wait 2.6s steps(1, end) infinite;
  }
  .error .eyes {
    animation: error 3.6s steps(1, end) infinite;
  }
  :global(:root[data-motion="reduced"]) .companion *,
  :global(:root[data-motion="reduced"]) .companion {
    animation: none !important;
  }
  @media (prefers-reduced-motion: reduce) {
    .companion *,
    .companion {
      animation: none !important;
    }
  }
</style>
