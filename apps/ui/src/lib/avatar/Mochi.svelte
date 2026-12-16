<script lang="ts">
  import type { AvatarProps } from "./identity";

  let { identity, state, size }: AvatarProps = $props();

  const bodies = {
    tuft:
      "M12 2.2 C13.5 3.6, 13.8 4.8, 13.2 5.4 C16.8 6, 19.5 9.4, 19.5 14 C19.5 18.4, 16.3 21, 12 21 C7.7 21, 4.5 18.4, 4.5 14 C4.5 9.2, 7.4 5.6, 11 5.2 C10.8 4, 11.3 2.8, 12 2.2 Z",
    pebble:
      "M12 6.5 C17.8 6.5, 21.5 9.6, 21.5 14 C21.5 18.2, 17.8 20.8, 12 20.8 C6.2 20.8, 2.5 18.2, 2.5 14 C2.5 9.6, 6.2 6.5, 12 6.5 Z",
    ears:
      "M6.5 3.5 C7.8 3.2, 8.8 4.8, 9 6.3 C9.9 6, 10.9 5.8, 12 5.8 C13.1 5.8, 14.1 6, 15 6.3 C15.2 4.8, 16.2 3.2, 17.5 3.5 C18.8 3.8, 18.4 6.5, 17.6 8 C19 9.6, 19.8 11.7, 19.8 14.2 C19.8 18.4, 16.5 21, 12 21 C7.5 21, 4.2 18.4, 4.2 14.2 C4.2 11.7, 5 9.6, 6.4 8 C5.6 6.5, 5.2 3.8, 6.5 3.5 Z",
    pear:
      "M11.25 5.4V3.3a1.3 1.3 0 1 1 1.5 0v2.1zM12 5 C15.2 5, 16.8 8.2, 17.8 11.2 C18.6 13.5, 19.2 14.8, 19.2 16.2 C19.2 19.2, 16.2 21, 12 21 C7.8 21, 4.8 19.2, 4.8 16.2 C4.8 14.8, 5.4 13.5, 6.2 11.2 C7.2 8.2, 8.8 5, 12 5 Z",
    bean:
      "M10.5 5.5 C15.2 4.8, 19.5 7.8, 19.8 13.2 C20 18, 16.8 21, 11.8 21 C6.8 21, 4 17.8, 4.5 13.5 C5 9.5, 6.5 6.1, 10.5 5.5 Z",
  };
</script>

<svg class="mochi {state}" width={size} height={size} viewBox="0 0 24 24" style:--color="var(--v-avatar-{identity.color})">
  {#if state === "permission"}
    <circle class="halo" cx="12" cy="12.5" r="10.6" />
  {:else if state === "tool"}
    <g class="orbit"><circle cx="20" cy="5.5" r="1.6" /></g>
  {/if}
  <g class="body">
    <path d={bodies[identity.shape]} />
    {#if state === "done"}
      <path class="line" d="M7.8 14.2q1.4-2.2 2.8 0M13.4 14.2q1.4-2.2 2.8 0" />
    {:else if state === "error"}
      <path class="line" d="m8.1 12.5 2.2 2.2m0-2.2-2.2 2.2m5.600-2.200 2.200 2.200m0-2.200-2.200 2.200" />
    {:else}
      <g class="eyes">
        {#if identity.eyes === "pill"}
          <rect x="8" y="12.2" width="2.2" height="3.2" rx="1.1" />
          <rect x="13.8" y="12.2" width="2.2" height="3.2" rx="1.1" />
        {:else}
          <ellipse cx="9.2" cy="13.6" rx="1.35" ry="1.65" />
          <ellipse cx="14.8" cy="13.6" rx="1.35" ry="1.65" />
        {/if}
      </g>
    {/if}
  </g>
</svg>

<style>
  .mochi {
    display: block;
    fill: var(--color);
  }
  .done {
    --color: var(--v-ok);
  }
  .error {
    --color: var(--v-danger);
  }
  .eyes,
  .line {
    fill: var(--v-avatar-eyes);
  }
  .line {
    fill: none;
    stroke: var(--v-avatar-eyes);
    stroke-width: 1.5;
    stroke-linecap: round;
  }
  .halo {
    fill: none;
    stroke: var(--v-accent);
    stroke-width: 1.4;
    stroke-dasharray: 3 2.5;
    transform-origin: 12px 12px;
    animation: pulse 1.7s ease-in-out infinite;
  }
  .body {
    transform-origin: 12px 19px;
  }
  .idle .body,
  .permission .body,
  .tool .body {
    animation: breathe 3.6s ease-in-out infinite;
  }
  .idle .eyes {
    transform-origin: 12px 13px;
    animation: blink 4.2s ease-in-out infinite;
  }
  .stream .body {
    animation: bounce 1.05s ease-in-out infinite;
  }
  .orbit {
    transform-origin: 12px 12px;
    animation: spin 2.3s linear infinite;
  }
  .done .body {
    animation: hop 2s ease-in-out 2;
  }
  .error .body {
    transform: rotate(-10deg);
  }
  @keyframes breathe {
    50% {
      transform: translateY(-1.2px) scaleY(1.035);
    }
  }
  @keyframes blink {
    96% {
      transform: scaleY(0.12);
    }
    92%,
    100% {
      transform: scaleY(1);
    }
  }
  @keyframes bounce {
    35% {
      transform: translateY(-1.8px) rotate(-2deg);
    }
    70% {
      transform: translateY(-1px) rotate(2deg);
    }
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  @keyframes pulse {
    0%,
    100% {
      opacity: 0.45;
      transform: scale(0.96);
    }
    50% {
      opacity: 0.95;
      transform: scale(1.05);
    }
  }
  @keyframes hop {
    40% {
      transform: translateY(-2.5px);
    }
  }
</style>
