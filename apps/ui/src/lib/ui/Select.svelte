<script lang="ts" generics="T extends string">
  let {
    value = $bindable(),
    options,
    label,
    disabled = false,
    onchange,
  }: {
    value: T;
    options: { value: T; label: string }[];
    label?: string;
    disabled?: boolean;
    onchange?: (value: T) => void;
  } = $props();
</script>

<label>
  {#if label}<span>{label}</span>{/if}
  <select bind:value {disabled} onchange={() => onchange?.(value)}>
    {#each options as option (option.value)}
      <option value={option.value}>{option.label}</option>
    {/each}
  </select>
</label>

<style>
  label {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  span {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  select:focus {
    border-color: var(--accent);
    outline: none;
  }
  select {
    min-height: var(--touch);
    padding: 0 var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    box-shadow: var(--recess-shadow);
    color: var(--text-1);
    font-size: var(--text-field);
  }
</style>
