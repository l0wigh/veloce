<script lang="ts">
  import { client, session } from "../stores";
  import { t } from "./messages";
  import Picker from "./Picker.svelte";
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
  const groups = $derived([
    {
      options: [
        {
          value: "",
          label: inherited ? t("model_inherited", { model: inherited }) : t("model_default"),
        },
      ],
    },
    ...withChosen(listed, value).map(({ provider, models }) => ({
      label: provider,
      options: models.map((model) => ({ value: toValue({ provider, model }), label: model })),
    })),
  ]);

  $effect(() => {
    if (session.status !== "open") return;
    if (!session.can("provider.list") || !session.can("provider.models")) return;
    availableModels(client)
      .then((found) => (listed = found))
      .catch(() => {});
  });
</script>

<Picker
  label={t("model")}
  icon="bot"
  {disabled}
  {groups}
  value={toValue(value)}
  onchange={(v) => onchange(fromValue(v))}
/>
