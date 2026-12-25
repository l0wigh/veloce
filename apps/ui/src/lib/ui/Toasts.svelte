<script lang="ts">
  import { toasts } from "./toast.svelte";

  // A popover sits above dialogs; showing it again brings it to the top.
  const raise = (element: HTMLElement) => {
    if (toasts.list.length === 0 || !element.showPopover) return;
    element.hidePopover();
    element.showPopover();
  };
</script>

<div class="toasts" popover="manual" aria-live="polite" {@attach raise}>
  {#each toasts.list as toast (toast.id)}
    <button type="button" class="toast {toast.tone}" onclick={() => toasts.dismiss(toast.id)}>
      {toast.message}
    </button>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    inset: auto var(--space-4) calc(72px + env(safe-area-inset-bottom)) var(--space-4);
    width: auto;
    max-width: 420px;
    margin: 0 0 0 auto;
    padding: 0;
    border: 0;
    background: none;
    overflow: visible;
  }
  .toasts:popover-open {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .toast {
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-key);
    text-align: left;
    box-shadow: var(--float-shadow);
    cursor: pointer;
  }
  .ok {
    border-color: var(--success);
  }
  .danger {
    border-color: var(--danger);
  }
</style>
