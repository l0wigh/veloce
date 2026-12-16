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
    gap: var(--v-space-1);
  }
  span {
    font-size: var(--v-text-sm);
    font-weight: 600;
  }
  select {
    min-height: var(--v-touch);
    padding: 0 var(--v-space-3);
    border: 1px solid var(--v-border-strong);
    border-radius: var(--v-radius-sm);
    background: var(--v-surface);
    font-size: 16px;
  }
</style>
