<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon from "./Icon.svelte";
  import { t } from "./messages";

  let {
    title,
    onclose,
    children,
    actions,
    wide = false,
  }: {
    title: string;
    onclose: () => void;
    children: Snippet;
    actions?: Snippet;
    wide?: boolean;
  } = $props();

  // The dialog element traps the focus and closes on Escape.
  const show = (dialog: HTMLDialogElement) => {
    dialog.showModal();
    return () => dialog.close();
  };
</script>

<dialog
  {@attach show}
  class:wide
  aria-label={title}
  oncancel={(e) => {
    e.preventDefault();
    onclose();
  }}
  onclick={(e) => e.target === e.currentTarget && onclose()}
>
  <div class="content">
    <header>
      <h2>{title}</h2>
      <button type="button" class="close" aria-label={t("close")} onclick={onclose}>
        <Icon name="close" />
      </button>
    </header>
    <div class="body">{@render children()}</div>
    {#if actions}<footer>{@render actions()}</footer>{/if}
  </div>
</dialog>

<style>
  dialog {
    width: min(480px, calc(100% - 2 * var(--v-space-4)));
    max-height: calc(100dvh - 2 * var(--v-space-4));
    padding: 0;
    border: 1px solid var(--v-border-strong);
    border-radius: var(--v-radius-lg);
    background: var(--v-surface);
    color: var(--v-ink);
    box-shadow: var(--v-shadow);
  }
  dialog.wide {
    width: min(1100px, calc(100% - 2 * var(--v-space-4)));
  }
  dialog::backdrop {
    background: var(--v-backdrop);
    backdrop-filter: blur(5px);
  }
  .content {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-4);
    padding: var(--v-space-5);
  }
  h2 {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--v-space-3);
  }
  .close {
    display: grid;
    place-items: center;
    width: var(--v-touch);
    height: var(--v-touch);
    border: 0;
    background: none;
    color: var(--v-muted);
    cursor: pointer;
  }
  footer {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: var(--v-space-2);
  }
</style>
