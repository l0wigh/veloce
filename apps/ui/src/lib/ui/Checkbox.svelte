<script lang="ts">
  let {
    checked = $bindable(false),
    label,
    hint,
    disabled = false,
  }: { checked?: boolean; label: string; hint?: string; disabled?: boolean } = $props();
</script>

<label>
  <input type="checkbox" bind:checked {disabled} />
  <span>
    {label}
    {#if hint}<small>{hint}</small>{/if}
  </span>
</label>

<style>
  label {
    display: flex;
    align-items: flex-start;
    gap: var(--v-space-3);
    min-height: var(--v-touch);
    cursor: pointer;
  }
  input {
    width: 18px;
    height: 18px;
    margin: 2px 0 0;
    accent-color: var(--v-accent);
  }
  small {
    display: block;
    color: var(--v-muted);
  }
</style>
