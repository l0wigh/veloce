<script lang="ts">
  import { bots } from "../stores";
  import { defaultLook, moodOf, paths, type AvatarState } from "./look";
  import type { Appearance } from "../proto/Appearance";

  // A bot's pixel companion: its drawing if it has one, else the one its name
  // gives. `look` shows a drawing that is not saved yet.
  let {
    bot,
    state = "idle",
    size = 28,
    look,
  }: { bot: string; state?: AvatarState; size?: number; look?: Appearance } = $props();

  const shown = $derived(look ?? bots.looks[bot] ?? defaultLook(bot));
  const d = $derived(paths(shown));
  const mood = $derived(moodOf(state));
</script>

<!-- Decorative: the bot's name is always written next to it. -->
<span class="companion {mood}" aria-hidden="true" data-mood={mood}>
  <svg width={size} height={size} viewBox="0 0 12 12" shape-rendering="crispEdges" class="pixel">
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

  /* Calm, a few seconds each. Stopped by the system preference and by "No animation". */
  @keyframes rest {
    0%, 94%, 100% { transform: scaleY(1); }
    97% { transform: scaleY(0.92); }
  }
  @keyframes work {
    0%, 30% { transform: translateX(1px); }
    35%, 65% { transform: translateX(0); }
    70%, 100% { transform: translateX(1px); }
  }
  @keyframes work-body {
    0%, 100% { transform: translateY(0); }
    50% { transform: translateY(-0.4px); }
  }
  @keyframes wait {
    0%, 82%, 100% { transform: translateY(-1px) scaleY(1); }
    88% { transform: translateY(-1px) scaleY(0.2); }
  }
  @keyframes error {
    0%, 90%, 100% { transform: translateX(0); }
    93%, 99% { transform: translateX(-0.4px); }
    96% { transform: translateX(0.4px); }
  }
  /* Without motion the state still reads: the eyes look aside at work, up when waiting. */
  .work .eyes {
    transform: translateX(1px);
  }
  .wait .eyes {
    transform: translateY(-1px);
  }
  .rest svg {
    animation: rest 4.2s ease-in-out infinite;
    transform-origin: 50% 100%;
  }
  .work .eyes {
    animation: work 3.2s steps(1, end) infinite;
  }
  .work svg {
    animation: work-body 1.6s ease-in-out infinite;
  }
  .wait .eyes {
    animation: wait 2.6s ease-in-out infinite;
    transform-origin: 50% 40%;
  }
  .error svg {
    animation: error 3.6s ease-in-out infinite;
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
