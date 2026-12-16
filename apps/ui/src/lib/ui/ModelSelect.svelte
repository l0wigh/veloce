<script lang="ts">
  import { client, session } from "../stores";
  import { t } from "./messages";
  import {
    availableModels,
    fromValue,
    toValue,
    withChosen,
    type ModelChoice,
    type ProviderModels,
  } from "./models";

  let {
    value,
    inherited,
    disabled = false,
    onchange,
  }: {
    /** `undefined`: nothing chosen, the bot's model applies. */
    value?: ModelChoice;
    /** The bot's model, shown on that choice. */
    inherited?: string;
    disabled?: boolean;
    onchange: (value: ModelChoice | undefined) => void;
  } = $props();

  let listed = $state.raw<ProviderModels[]>([]);
  const groups = $derived(withChosen(listed, value));

  $effect(() => {
    if (session.status !== "open") return;
    if (!session.can("provider.list") || !session.can("provider.models")) return;
    availableModels(client)
      .then((found) => (listed = found))
      .catch(() => {});
  });
</script>

<label>
  <span>{t("model")}</span>
  <select
    {disabled}
    bind:value={() => toValue(value), (v) => onchange(fromValue(v))}
  >
    <option value="">
      {inherited ? t("model_inherited", { model: inherited }) : t("model_default")}
    </option>
    {#each groups as group (group.provider)}
      <optgroup label={group.provider}>
        {#each group.models as model (model)}
          <option value={toValue({ provider: group.provider, model })}>{model}</option>
        {/each}
      </optgroup>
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
    min-width: 0;
    max-width: 100%;
    min-height: var(--v-touch);
    padding: 0 var(--v-space-3);
    border: 1px solid var(--v-border-strong);
    border-radius: var(--v-radius-sm);
    background: var(--v-surface);
    font-size: 16px;
  }
</style>
