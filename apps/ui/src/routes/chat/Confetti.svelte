<script lang="ts">
  import { onMount } from "svelte";
  import { prefs } from "../../lib/stores/prefs.svelte";
  import { CONFETTI, confettiPieces } from "./goals";

  /** A burst of square pixels over the card, about one second; nothing if motion is reduced. */
  let { ondone }: { ondone: () => void } = $props();

  const still =
    prefs.noMotion ||
    (typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches);
  const pieces = confettiPieces();

  onMount(() => {
    const timer = setTimeout(ondone, still ? 0 : CONFETTI.ms + 100);
    return () => clearTimeout(timer);
  });
</script>

{#if !still}
  <div class="confetti" aria-hidden="true" data-confetti>
    {#each pieces as p, i (i)}
      <i
        style:left="{p.x}%"
        style:--dx="{p.dx}px"
        style:--up="{p.up}px"
        style:--fall="{p.fall}px"
        style:--delay="{p.delay}ms"
        style:--size="{p.size}px"
        style:--tone="var({CONFETTI.tones[p.tone]})"
      ></i>
    {/each}
  </div>
{/if}

<style>
  .confetti {
    position: absolute;
    inset: 0;
    z-index: 2;
    overflow: visible;
    pointer-events: none;
  }
  i {
    position: absolute;
    top: 30%;
    width: var(--size);
    height: var(--size);
    background: var(--tone);
    image-rendering: pixelated;
    border-radius: 0;
    opacity: 0;
    animation: burst 1s steps(10, end) var(--delay) 1 both;
  }
  @keyframes burst {
    0% {
      opacity: 1;
      transform: translate(0, 0);
    }
    35% {
      opacity: 1;
      transform: translate(calc(var(--dx) * 0.6), var(--up));
    }
    85% {
      opacity: 1;
    }
    100% {
      opacity: 0;
      transform: translate(var(--dx), var(--fall));
    }
  }
</style>
