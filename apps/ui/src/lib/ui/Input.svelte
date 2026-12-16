<script lang="ts">
  import type { HTMLInputAttributes } from "svelte/elements";

  let {
    value = $bindable(""),
    label,
    hint,
    error,
    multiline = false,
    rows = 4,
    mono = false,
    element = $bindable(),
    ...rest
  }: Omit<HTMLInputAttributes, "value"> & {
    value?: string | number;
    label?: string;
    hint?: string;
    error?: string;
    multiline?: boolean;
    rows?: number;
    mono?: boolean;
    element?: HTMLInputElement | HTMLTextAreaElement;
  } = $props();
</script>

<label>
  {#if label}<span class="label">{label}</span>{/if}
  {#if multiline}
    <textarea
      bind:this={element}
      bind:value
      class:mono
      {rows}
      aria-invalid={!!error}
      {...rest as import("svelte/elements").HTMLTextareaAttributes}
    ></textarea>
  {:else}
    <input bind:this={element} bind:value class:mono aria-invalid={!!error} {...rest} />
  {/if}
  {#if error}
    <span class="error" role="alert">{error}</span>
  {:else if hint}
    <span class="hint">{hint}</span>
  {/if}
</label>

<style>
  label {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-1);
    width: 100%;
  }
  .label {
    font-size: var(--v-text-sm);
    font-weight: 600;
  }
  input,
  textarea {
    width: 100%;
    min-height: var(--v-touch);
    padding: var(--v-space-2) var(--v-space-3);
    border: 1px solid var(--v-border-strong);
    border-radius: var(--v-radius-sm);
    background: var(--v-surface);
    /* Below 16px, iOS zooms into the field. */
    font-size: 16px;
  }
  textarea {
    resize: vertical;
  }
  [aria-invalid="true"] {
    border-color: var(--v-danger);
  }
  .mono {
    font-family: var(--v-font-mono);
  }
  .hint {
    font-size: var(--v-text-xs);
    color: var(--v-muted);
  }
  .error {
    font-size: var(--v-text-xs);
    color: var(--v-danger);
  }
</style>
