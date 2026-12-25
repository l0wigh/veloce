<script lang="ts">
  import type { Snippet } from "svelte";
  import Button from "./Button.svelte";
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
      <Button icon aria-label={t("close")} title={t("close")} onclick={onclose}>
        <Icon name="close" />
      </Button>
    </header>
    <div class="body">{@render children()}</div>
    {#if actions}<footer>{@render actions()}</footer>{/if}
  </div>
</dialog>

<style>
  dialog {
    width: min(var(--modal-width), calc(100% - 2 * var(--space-4)));
    max-height: calc(100dvh - 2 * var(--space-4));
    padding: 0;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    background: var(--surface-2);
    color: var(--text-1);
    box-shadow: var(--float-shadow);
  }
  dialog.wide {
    width: min(var(--modal-width-wide), calc(100% - 2 * var(--space-4)));
  }
  dialog::backdrop {
    background: var(--overlay);
  }
  .content {
    display: flex;
    flex-direction: column;
    gap: 0;
  }
  .body {
    padding: var(--space-4);
  }
  h2 {
    font-size: var(--text-md);
    min-width: 0;
    overflow-wrap: anywhere;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: 9px 10px 9px var(--space-4);
    border-bottom: 1px solid var(--border);
  }
  footer {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: var(--space-2);
    padding: var(--space-3) var(--space-4);
    border-top: 1px solid var(--border);
    background: var(--surface);
  }
</style>
