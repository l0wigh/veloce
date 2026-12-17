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
    gap: var(--space-1);
    width: 100%;
  }
  .label {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  input,
  textarea {
    width: 100%;
    min-height: var(--touch);
    padding: var(--space-2) var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    box-shadow: var(--recess-shadow);
    color: var(--text-1);
    /* Below 16px, iOS zooms into the field. */
    font-size: var(--text-field);
  }
  textarea {
    resize: vertical;
  }
  input:focus,
  textarea:focus {
    border-color: var(--accent);
    outline: none;
  }
  [aria-invalid="true"] {
    border-color: var(--danger);
  }
  .mono {
    font-family: var(--font-mono);
  }
  .hint {
    font-size: var(--text-xs);
    color: var(--text-2);
  }
  .error {
    font-size: var(--text-xs);
    color: var(--danger);
  }
</style>
