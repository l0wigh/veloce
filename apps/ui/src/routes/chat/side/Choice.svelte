<script lang="ts">
  /** A compact list to choose from, for a toolbar. */
  let {
    value,
    label,
    options,
    onchoose,
  }: {
    value: string;
    label: string;
    options: { value: string; label: string }[];
    onchoose: (value: string) => void;
  } = $props();
</script>

<select {value} aria-label={label} onchange={(e) => onchoose(e.currentTarget.value)}>
  {#each options as option (option.value)}
    <option value={option.value}>{option.label}</option>
  {/each}
</select>

<style>
  select {
    min-width: 0;
    max-width: 100%;
    height: var(--touch-sm);
    padding: 0 var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-xs);
    text-overflow: ellipsis;
  }
  @media (max-width: 799px) {
    select {
      height: var(--touch);
      font-size: var(--text-field);
    }
  }
</style>
