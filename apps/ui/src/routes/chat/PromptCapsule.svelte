<script lang="ts">
  import type { Effort } from "../../lib/proto/Effort";
  import { client, conversations, session } from "../../lib/stores";
  import { DiodeGauge, showError, type ModelChoice } from "../../lib/ui";
  import { t as words } from "../../lib/ui/messages";
  import {
    availableModels,
    fromValue,
    toValue,
    withChosen,
    type ProviderModels,
  } from "../../lib/ui/models";
  import { lights } from "./effort";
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

  const KEYS = ["default", "off", "low", "medium", "high", "max"] as const;
  const effortOptions = $derived(
    KEYS.map((key) => {
      const level = key === "default" ? undefined : (key as Effort);
      return {
        value: level ?? "",
        gauge: { level: lights(level) },
        label: words(`effort_${key}`),
        hint:
          key === "default" && botReasoning
            ? words("effort_inherited", { level: words(`effort_${botReasoning}`) })
            : words(`effort_hint_${key}`),
        short: words(`effort_short_${key}`),
      };
    }),
  );
  const current = $derived(effortOptions.find((o) => o.value === (reasoning ?? "")));
  const effortName = $derived(current?.label ?? "");

  // The dot before the model: the colour of its provider, always the same for a name.
  const provider = $derived(
    model?.provider ?? listed.find((p) => botModel && p.models.includes(botModel))?.provider,
  );
  const toggle = (name: string) => onmenu(menu === name ? null : name);
</script>

{#if canModel || canEffort}
  <div class="capsule model-trigger">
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
        <span class="provider model-dot" data-provider={provider || "default"} aria-hidden="true"></span>
        <span class="name truncate">{modelName}</span>
      </button>
    {/if}
    {#if canModel && canEffort}<span class="prompt-mid-dot" aria-hidden="true">·</span>{/if}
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
        <DiodeGauge level={lights(reasoning)} />
        <span class="name long effort-label">{effortName}</span>
        <span class="name short">{current?.short}</span>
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
    align-items: center;
    flex: 0 1 auto;
    min-width: 0;
    height: var(--key-height);
    border: 0;
    border-radius: 8px;
    background: transparent;
  }
  .half {
    position: relative;
    display: inline-flex;
    align-items: center;
    align-self: stretch;
    gap: 5px;
    min-width: 0;
    height: var(--key-height);
    padding: 0 9px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
    transition: background-color var(--dur-fast) ease, color var(--dur-fast) ease;
  }
  .half::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 0;
    right: 0;
    height: var(--touch-target);
    transform: translateY(-50%);
  }
  @media (hover: hover) and (pointer: fine) {
    .half:hover:not(:disabled) {
      background: var(--surface-hover);
      color: var(--text-1);
    }
  }
  .half[aria-expanded="true"] {
    background: var(--surface-hover);
    color: var(--text-1);
  }
  .half:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .prompt-mid-dot {
    flex-shrink: 0;
    color: var(--text-3);
  }
  .model {
    flex: 0 1 auto;
  }
  .effort {
    flex-shrink: 0;
  }
  .provider {
    flex-shrink: 0;
    width: var(--pill-dot);
    height: var(--pill-dot);
    border-radius: var(--radius-pill);
    background: var(--text-3);
  }
  .provider[data-provider="anthropic"],
  .provider[data-provider="claude-code"] {
    background: var(--avatar-4);
  }
  .provider[data-provider="openai"],
  .provider[data-provider="gemini"] {
    background: var(--avatar-1);
  }
  .provider[data-provider="openrouter"] {
    background: var(--avatar-6);
  }
  .provider[data-provider="mistral"] {
    background: var(--avatar-3);
  }
  .provider[data-provider="deepseek"],
  .provider[data-provider="opencode-go"] {
    background: var(--avatar-2);
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .short {
    display: none;
  }
  @media (max-width: 799px) {
    .capsule,
    .half {
      height: 34px;
    }
    .model .name {
      max-width: 110px;
    }
    .effort .name {
      display: none;
    }
  }
</style>
