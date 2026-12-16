<script lang="ts">
  import type { Effort } from "../proto/Effort";
  import { t } from "./messages";
  import Select from "./Select.svelte";

  let {
    value = $bindable(),
    label = t("effort"),
    disabled = false,
    inherited,
    onchange,
  }: {
    /** `undefined`: nothing chosen, the level comes from further up. */
    value?: Effort;
    label?: string;
    disabled?: boolean;
    /** The level that applies when nothing is chosen here (the bot's), shown on that choice. */
    inherited?: Effort;
    onchange?: (value: Effort | undefined) => void;
  } = $props();

  const levels = ["off", "low", "medium", "high", "max"] as const;
  const options = $derived([
    {
      value: "",
      label: inherited
        ? t("effort_inherited", { level: t(`effort_${inherited}`) })
        : t("effort_default"),
    },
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
