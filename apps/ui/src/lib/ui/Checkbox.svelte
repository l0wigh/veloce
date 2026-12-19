<script lang="ts">
  let {
    checked = $bindable(false),
    label,
    hint,
    disabled = false,
    onchange,
  }: {
    checked?: boolean;
    label: string;
    hint?: string;
    disabled?: boolean;
    /** After the person ticked or cleared it. */
    onchange?: (checked: boolean) => void;
  } = $props();
</script>

<label>
  <input type="checkbox" bind:checked {disabled} onchange={() => onchange?.(checked)} />
  <span>
    {label}
    {#if hint}<small>{hint}</small>{/if}
  </span>
</label>

<style>
  label {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    min-height: var(--touch);
    cursor: pointer;
  }
  input {
    width: 18px;
    height: 18px;
    margin: calc((var(--touch) - 18px) / 2) 0 0;
    accent-color: var(--accent);
  }
  small {
    display: block;
    color: var(--text-2);
  }
</style>
