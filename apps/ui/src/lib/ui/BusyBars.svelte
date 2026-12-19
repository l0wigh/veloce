<script lang="ts">
  /** Three square pixel bars, breathing calmly: something is running. `label` is read by screen readers. */
  let { label }: { label?: string } = $props();
</script>

<span class="busy" role={label ? "img" : undefined} aria-label={label} aria-hidden={label ? undefined : "true"}
  ><i></i><i></i><i></i></span
>

<style>
  .busy {
    display: inline-flex;
    flex-shrink: 0;
    align-items: flex-end;
    gap: 2px;
    height: 10px;
  }
  .busy i {
    width: 3px;
    height: 3px;
    background: var(--tool-color, var(--accent));
    animation: busy 1.2s ease-in-out infinite;
  }
  .busy i:nth-child(2) {
    animation-delay: 0.2s;
  }
  .busy i:nth-child(3) {
    animation-delay: 0.4s;
  }
  @keyframes busy {
    0%,
    100% {
      height: 3px;
      opacity: 0.5;
    }
    50% {
      height: 9px;
      opacity: 1;
    }
  }
  :global(:root[data-motion="reduced"]) .busy i {
    animation: none;
  }
  @media (prefers-reduced-motion: reduce) {
    .busy i {
      animation: none;
    }
  }
</style>
