<script lang="ts">
  import type { Snippet } from "svelte";
  import type { HTMLButtonAttributes } from "svelte/elements";
  import Spinner from "./Spinner.svelte";

  let {
    variant = "secondary",
    small = false,
    block = false,
    busy = false,
    type = "button",
    disabled = false,
    class: extra = "",
    children,
    ...rest
  }: HTMLButtonAttributes & {
    variant?: "primary" | "secondary" | "danger" | "ghost";
    small?: boolean;
    block?: boolean;
    /** Shows a spinner and refuses clicks. */
    busy?: boolean;
    children: Snippet;
  } = $props();
</script>

<button {type} class="btn {variant} {extra}" class:small class:block disabled={disabled || busy} {...rest}>
  {#if busy}<Spinner size={14} />{/if}
  {@render children()}
</button>

<style>
  .btn {
    min-height: var(--v-touch);
    padding: 0 var(--v-space-4);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--v-space-2);
    border: 1px solid var(--v-border-strong);
    border-radius: var(--v-radius-sm);
    background: var(--v-surface-2);
    font-size: var(--v-text-sm);
    font-weight: 600;
    cursor: pointer;
  }
  .primary {
    background: var(--v-accent);
    border-color: var(--v-accent);
    color: var(--v-accent-ink);
  }
  .danger {
    background: var(--v-danger-soft);
    border-color: var(--v-danger);
    color: var(--v-danger);
  }
  .ghost {
    background: transparent;
    border-color: transparent;
    color: var(--v-muted);
  }
  .small {
    min-height: 30px;
    padding: 0 var(--v-space-3);
    border-radius: var(--v-radius-xs);
  }
  .block {
    width: 100%;
  }
  .btn:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
