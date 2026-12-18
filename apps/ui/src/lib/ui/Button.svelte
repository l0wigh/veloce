<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import Spinner from "./Spinner.svelte";

  let {
    variant = "standard",
    small = false,
    block = false,
    square = false,
    icon = false,
    busy = false,
    type = "button",
    disabled = false,
    class: extra = "",
    children,
    ...rest
  }: HTMLButtonAttributes & {
    /** "secondary" is the old name of "standard". */
    variant?: "primary" | "standard" | "secondary" | "selected" | "success" | "danger" | "ghost";
    small?: boolean;
    block?: boolean;
    /** A square key for one icon: give it an aria-label. */
    square?: boolean;
    /** The 34px key of the mock-up (the 40px tap area is invisible): give it an aria-label. */
    icon?: boolean;
    /** Shows a spinner and refuses clicks. */
    busy?: boolean;
    children: Snippet;
  } = $props();
</script>

<button
  {type}
  class="key {variant === 'secondary' ? 'standard' : variant} {extra}"
  class:small
  class:block
  class:square
  class:icon
  disabled={disabled || busy}
  {...rest}
>
  {#if busy}<Spinner size={14} />{/if}
  {@render children()}
</button>

<style>
  /* A PBT key: glint on top, lip below. Hover changes the background only;
     pressing sinks it and squashes the lip. */
  .key {
    --bg: var(--key-bg);
    --bg-hover: var(--key-bg-hover);
    --edge: var(--key-border);
    --ink: var(--key-text);
    --lip: var(--key-shadow);
    --lip-pressed: var(--key-shadow-pressed);
    min-height: var(--touch);
    padding: 0 var(--space-4);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    border: 1px solid var(--edge);
    border-radius: var(--radius-sm);
    background-color: var(--bg);
    color: var(--ink);
    box-shadow: var(--lip);
    transform: translateY(0);
    transition:
      background-color var(--dur-fast) ease,
      color var(--dur-fast) ease,
      transform var(--dur-press) ease-out,
      box-shadow var(--dur-press) ease-out;
    font-size: var(--text-sm);
    font-weight: 600;
    line-height: 1.2;
    white-space: nowrap;
    user-select: none;
    cursor: pointer;
  }
  .key:hover:not(:disabled) {
    background-color: var(--bg-hover);
  }
  .key:active:not(:disabled) {
    transform: translateY(var(--press-depth));
    box-shadow: var(--lip-pressed);
  }
  .primary {
    --bg: var(--key-primary-bg);
    --bg-hover: var(--key-primary-bg-hover);
    --edge: var(--key-primary-border);
    --ink: var(--on-accent);
    --lip: var(--key-primary-shadow);
    --lip-pressed: var(--key-primary-shadow-pressed);
  }
  .success {
    --bg: var(--key-success-bg);
    --bg-hover: var(--key-success-bg-hover);
    --edge: var(--key-success-border);
    --ink: var(--on-accent);
    --lip: var(--key-success-shadow);
    --lip-pressed: var(--key-success-shadow-pressed);
  }
  .danger {
    --bg: var(--key-danger-bg);
    --bg-hover: var(--key-danger-bg-hover);
    --edge: var(--key-danger-border);
    --ink: var(--on-danger);
    --lip: var(--key-danger-shadow);
    --lip-pressed: var(--key-danger-shadow-pressed);
  }
  .selected {
    --bg: var(--key-selected-bg);
    --bg-hover: var(--key-selected-bg-hover);
    --edge: var(--accent-border);
    --ink: var(--key-selected-text);
  }
  /* Tertiary: no key, no lip, nothing to press. */
  .ghost {
    --bg: transparent;
    --bg-hover: var(--surface-2);
    --edge: transparent;
    --ink: var(--text-2);
    --lip: none;
    --lip-pressed: none;
  }
  .ghost:hover:not(:disabled) {
    color: var(--text-1);
  }
  .ghost:active:not(:disabled) {
    transform: none;
  }
  .small {
    position: relative;
    min-height: var(--touch-sm);
    padding: 0 9px;
    border-radius: 7px;
    font-size: var(--text-xs);
  }
  /* Invisible: the tap area reaches 40px without making the key bigger. */
  .small::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: max(100%, var(--touch-target));
    height: var(--touch-target);
    transform: translate(-50%, -50%);
  }
  .icon {
    position: relative;
    width: var(--key-icon);
    min-width: 0;
    height: var(--key-icon);
    min-height: var(--key-icon);
    padding: 0;
  }
  /* Invisible: the tap area reaches 40px without making the key bigger. */
  .icon::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: var(--touch-target);
    height: var(--touch-target);
    transform: translate(-50%, -50%);
  }
  .square {
    width: var(--key-square);
    min-width: 0;
    padding: 0;
  }
  .square.small {
    width: var(--key-square-sm);
  }
  .block {
    width: 100%;
  }
  .key:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
</style>
