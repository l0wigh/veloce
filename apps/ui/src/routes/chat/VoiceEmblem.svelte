<script lang="ts">
  import { Icon } from "../../lib/ui";
  import type { CallState } from "../../lib/voice/types";

  // One drawing per state of the call. Only transform and opacity move.
  let { state }: { state: CallState } = $props();
</script>

<span class="emblem {state}" data-emblem={state} aria-hidden="true">
  {#if state === "connecting"}
    <span class="ring dashed spin"></span><Icon name="mic" size={18} />
  {:else if state === "listening"}
    <span class="ring breath"></span><Icon name="mic" size={18} />
  {:else if state === "user_speaking" || state === "bot_speaking"}
    <span class="bars"><i></i><i></i><i></i><i></i></span>
  {:else if state === "transcribing"}
    <span class="track"><i></i></span>
  {:else if state === "thinking"}
    <span class="dots"><i></i><i></i><i></i></span>
  {:else if state === "tool"}
    <span class="ring dashed spin"></span><Icon name="tool-shell" size={18} />
  {:else if state === "muted"}
    <Icon name="mic-off" size={18} />
  {:else}
    <Icon name="alert" size={18} />
  {/if}
</span>

<style>
  .emblem {
    --tone: var(--accent-text);
    position: relative;
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 42px;
    height: 42px;
    border: 1.5px solid var(--accent);
    border-radius: var(--radius-pill);
    background: var(--accent-soft);
    color: var(--tone);
  }
  .thinking,
  .bot_speaking {
    border-color: var(--success);
    background: var(--success-soft);
    color: var(--success-text);
  }
  .tool {
    border-color: var(--accent-warn);
    background: var(--accent-warn-soft);
    color: var(--warn-text);
  }
  .muted {
    border-color: var(--border-strong);
    background: var(--recessed);
    color: var(--text-3);
  }
  .error {
    border-color: var(--danger);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  .ring {
    position: absolute;
    inset: -4px;
    border: 1.5px solid currentColor;
    border-radius: var(--radius-pill);
    pointer-events: none;
  }
  .dashed {
    border-style: dashed;
  }
  .spin {
    animation: spin 1.4s linear infinite;
  }
  .breath {
    opacity: 0.55;
    animation: breath 2.1s ease-in-out infinite;
  }
  .bars {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    height: 20px;
  }
  .bars i {
    width: 3px;
    height: 18px;
    border-radius: 2px;
    background: currentColor;
    transform: scaleY(0.6);
    animation: wave 0.72s ease-in-out infinite;
  }
  .bars i:nth-child(2) {
    transform: scaleY(0.95);
    animation-duration: 0.58s;
    animation-delay: 0.12s;
  }
  .bars i:nth-child(3) {
    transform: scaleY(0.75);
    animation-duration: 0.82s;
    animation-delay: 0.22s;
  }
  .bars i:nth-child(4) {
    transform: scaleY(0.45);
    animation-duration: 0.64s;
    animation-delay: 0.15s;
  }
  .track {
    display: flex;
    justify-content: center;
    width: 24px;
    height: 3px;
    overflow: hidden;
    border-radius: 2px;
    background: var(--border-strong);
  }
  .track i {
    width: 10px;
    background: currentColor;
    animation: scan 1.2s ease-in-out infinite;
  }
  .dots {
    display: inline-flex;
    gap: 4px;
  }
  .dots i {
    width: 5px;
    height: 5px;
    border-radius: 1px;
    background: currentColor;
    animation: dot 1s ease-in-out infinite;
  }
  .dots i:nth-child(2) {
    animation-delay: 0.18s;
  }
  .dots i:nth-child(3) {
    animation-delay: 0.36s;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @keyframes breath {
    50% {
      transform: scale(1.1);
      opacity: 1;
    }
  }
  @keyframes wave {
    0%,
    100% {
      transform: scaleY(0.32);
    }
    50% {
      transform: scaleY(1);
    }
  }
  @keyframes scan {
    0%,
    100% {
      transform: translateX(-8px);
    }
    50% {
      transform: translateX(8px);
    }
  }
  @keyframes dot {
    0%,
    100% {
      opacity: 0.25;
      transform: translateY(0);
    }
    50% {
      opacity: 1;
      transform: translateY(-2px);
    }
  }
  /* Also stopped by the global rules; said here for the still drawing to stay. */
  @media (prefers-reduced-motion: reduce) {
    .emblem * {
      animation: none;
    }
  }
</style>
