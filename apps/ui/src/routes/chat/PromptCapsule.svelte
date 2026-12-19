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
  const tone = (name: string | undefined) => {
    if (!name) return "var(--text-3)";
    let h = 0;
    for (const c of name) h = (h * 31 + c.charCodeAt(0)) >>> 0;
    return `var(--avatar-${(h % 6) + 1})`;
  };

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
        <span class="provider" style:background={tone(provider)} aria-hidden="true"></span>
        <span class="name">{modelName}</span>
      </button>
    {/if}
    {#if canModel && canEffort}<span class="div" aria-hidden="true"></span>{/if}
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
        <span class="name long">{effortName}</span>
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
  /* The split capsule of the mock-up: a 34px key, two halves and a fine filet between. */
  .capsule {
    position: relative;
    display: inline-flex;
    align-items: center;
    flex: 0 1 auto;
    min-width: 0;
    height: var(--key-icon);
    border: 1px solid var(--key-border);
    border-radius: var(--radius-sm);
    background: var(--key-bg);
    box-shadow: var(--key-shadow);
    transform: translateY(0);
    transition:
      transform var(--dur-press) ease-out,
      box-shadow var(--dur-press) ease-out;
  }
  .capsule:has(.half:active:not(:disabled)) {
    transform: translateY(var(--press-depth));
    box-shadow: var(--key-shadow-pressed);
  }
  .half {
    position: relative;
    display: inline-flex;
    align-items: center;
    align-self: stretch;
    gap: 5px;
    min-width: 0;
    padding: 0 9px;
    border: 0;
    background: none;
    color: var(--key-text);
    font-size: var(--text-xs);
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
    transition: background-color var(--dur-fast) ease;
  }
  .half:first-child {
    border-radius: 7px 0 0 7px;
  }
  .half:last-child {
    border-radius: 0 7px 7px 0;
  }
  .half:only-child {
    border-radius: 7px;
  }
  /* Invisible: the tap area reaches 40px without making the capsule bigger. */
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
      background: var(--key-bg-hover);
    }
  }
  .half[aria-expanded="true"] {
    background: var(--key-selected-bg);
    color: var(--key-selected-text);
  }
  .half:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .div {
    flex-shrink: 0;
    width: 1px;
    height: 16px;
    background: var(--line-strong);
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
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .short {
    display: none;
  }
  /* On a phone the level has its short word. */
  @media (max-width: 559px) {
    .long {
      display: none;
    }
    .short {
      display: inline;
    }
  }
</style>
