<script lang="ts">
  import type { Effort } from "../proto/Effort";
  import { t } from "./messages";
  import Select from "./Select.svelte";

  let {
    value = $bindable(),
    label = t("effort"),
    disabled = false,
    onchange,
  }: {
    /** `undefined`: nothing chosen, the level comes from further up. */
    value?: Effort;
    label?: string;
    disabled?: boolean;
    onchange?: (value: Effort | undefined) => void;
  } = $props();

  const levels = ["off", "low", "medium", "high", "max"] as const;
  const options = $derived([
    { value: "", label: t("effort_default") },
    ...levels.map((level) => ({ value: level, label: t(`effort_${level}`) })),
  ]);
</script>

<Select
  {label}
  {disabled}
  {options}
  bind:value={() => value ?? "", (v) => (value = (v || undefined) as Effort | undefined)}
  onchange={(v) => onchange?.((v || undefined) as Effort | undefined)}
/>
