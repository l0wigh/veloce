<script lang="ts">
  import type { Effort } from "../../lib/proto/Effort";
  import { client, conversations, session } from "../../lib/stores";
  import { DiodeGauge, Icon, showError, type ModelChoice } from "../../lib/ui";
  import { t as words } from "../../lib/ui/messages";
  import {
    availableModels,
    fromValue,
    toValue,
    withChosen,
    type ProviderModels,
  } from "../../lib/ui/models";
  import { EFFORTS, lights } from "./effort";
  import ListMenu from "./ListMenu.svelte";

  /** The split capsule [Model | Thinking] of the prompt: each half opens its own floating list. */
  let {
    id,
    model,
    botModel,
    reasoning,
    botReasoning,
    connected,
    running,
    menu,
    onmenu,
  }: {
    id: number;
    /** The conversation's own; without it, the bot's. */
    model?: ModelChoice;
    botModel?: string;
    reasoning?: Effort;
    botReasoning?: Effort;
    connected: boolean;
    running: boolean;
    /** Which floating card of the prompt is open. */
    menu: string | null;
    onmenu: (menu: string | null) => void;
  } = $props();

  const canModel = $derived(session.can("conversation.set_model"));
  const canEffort = $derived(session.can("conversation.set_reasoning"));

  let listed = $state.raw<ProviderModels[]>([]);
  $effect(() => {
    if (session.status !== "open") return;
    if (!session.can("provider.list") || !session.can("provider.models")) return;
    availableModels(client)
      .then((found) => (listed = found))
      .catch(() => {});
  });

  const modelGroups = $derived([
    {
      options: [
        {
          value: "",
          label: botModel
            ? words("model_inherited", { model: botModel })
            : words("model_default"),
        },
      ],
    },
    ...withChosen(listed, model).map(({ provider, models }) => ({
      label: provider,
      options: models.map((m) => ({ value: toValue({ provider, model: m }), label: m })),
    })),
  ]);
  const modelName = $derived(
    modelGroups.flatMap((g) => g.options).find((o) => o.value === toValue(model))?.label ?? "",
  );

  const effortOptions = $derived([
    {
      value: "",
      level: lights(botReasoning),
      label: botReasoning
        ? words("effort_inherited", { level: words(`effort_${botReasoning}`) })
        : words("effort_default"),
    },
    ...EFFORTS.map((level) => ({
      value: level,
      level: lights(level),
      label: words(`effort_${level}`),
    })),
  ]);
  const effortName = $derived(
    effortOptions.find((o) => o.value === (reasoning ?? ""))?.label ?? "",
  );
  const effortLights = $derived(lights(reasoning ?? botReasoning));

  const toggle = (name: string) => onmenu(menu === name ? null : name);
</script>

{#if canModel || canEffort}
  <div class="capsule">
    {#if canModel}
      <button
        type="button"
        class="half model"
        data-popup-key
        aria-haspopup="listbox"
        aria-expanded={menu === "model"}
        aria-label="{words('model')}: {modelName}"
        title="{words('model')}: {modelName}"
        disabled={!connected || running}
        onclick={() => toggle("model")}
      >
        <Icon name="bot" size={14} />
        <span class="name">{modelName}</span>
      </button>
    {/if}
    {#if canEffort}
      <button
        type="button"
        class="half effort"
        data-popup-key
        aria-haspopup="listbox"
        aria-expanded={menu === "effort"}
        aria-label="{words('effort')}: {effortName}"
        title="{words('effort')}: {effortName}"
        disabled={!connected}
        onclick={() => toggle("effort")}
      >
        <DiodeGauge level={effortLights ?? 0} />
        <span class="name">{effortName}</span>
      </button>
    {/if}
  </div>

  {#if menu === "model" && canModel}
    <ListMenu
      label={words("model")}
      groups={modelGroups}
      value={toValue(model)}
      onclose={() => onmenu(null)}
      onchoose={(v) => {
        onmenu(null);
        conversations.setModel(id, fromValue(v)).catch(showError);
      }}
    />
  {:else if menu === "effort" && canEffort}
    <ListMenu
      label={words("effort")}
      groups={[{ options: effortOptions }]}
      value={reasoning ?? ""}
      onclose={() => onmenu(null)}
      onchoose={(v) => {
        onmenu(null);
        conversations.setReasoning(id, v ? (v as Effort) : null).catch(showError);
      }}
    />
  {/if}
{/if}

<style>
  .capsule {
    display: inline-flex;
    align-items: stretch;
    flex: 0 1 auto;
    min-width: 0;
    height: var(--key-square);
    overflow: hidden;
    /* An outline, not a border: the halves keep the whole 40px of height to tap. */
    outline: 1px solid var(--key-border);
    outline-offset: -1px;
    border-radius: var(--radius-sm);
    background: var(--key-bg);
    box-shadow: var(--key-shadow);
  }
  .half {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    padding: 0 var(--space-3);
    border: 0;
    background: none;
    color: var(--key-text);
    font-size: var(--text-sm);
    font-weight: 600;
    cursor: pointer;
  }
  .half + .half {
    border-left: 1px solid var(--key-border);
  }
  .half:hover:not(:disabled) {
    background: var(--key-bg-hover);
  }
  .half[aria-expanded="true"] {
    background: var(--key-selected-bg);
    color: var(--key-selected-text);
  }
  .half:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .model {
    flex: 0 1 auto;
  }
  .effort {
    flex-shrink: 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* On a phone the level is told by the gauge alone. */
  @media (max-width: 559px) {
    .effort .name {
      display: none;
    }
  }
</style>
