<script lang="ts">
  import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
  import { client, session } from "../../lib/stores";
  import { Button, errorText, Input, Select, showError, Spinner, toasts } from "../../lib/ui";
  import { defaultProvider, needsKey, providerName } from "./form";
  import { t } from "./messages";

  let {
    provider = $bindable(),
    model = $bindable(),
    models = $bindable([]),
    error,
    providerError,
    disabled = false,
    onprovider,
  }: {
    provider: string;
    model: string;
    /** What the provider lists, empty if it cannot. */
    models?: string[];
    /** About the model. */
    error?: string;
    providerError?: string;
    disabled?: boolean;
    /** The person picked another provider. */
    onprovider: (name: string) => void;
  } = $props();

  const OTHER = "\0other";

  let providers = $state.raw<ProviderInfo[]>([]);
  let loading = $state(false);
  let failure = $state("");
  let typing = $state(false);
  let key = $state("");
  let saving = $state(false);
  let replacing = $state(false);
  let asked = 0;

  const current = $derived(providers.find((p) => p.name === provider));
  const missing = $derived(!!current && needsKey(current));

  function label(name: string) {
    if (name === "claude-code") return t("provider_claude_code");
    if (name === "ollama") return t("provider_ollama");
    return providerName(name) ?? name;
  }

  const providerOptions = $derived.by(() => {
    const options = providers.map((p) => ({
      value: p.name,
      label: t(needsKey(p) ? "no_key" : "ready", { name: label(p.name) }),
    }));
    // A bot may name a provider this server does not list.
    if (provider && !current) options.push({ value: provider, label: provider });
    return options;
  });

  const modelOptions = $derived([
    { value: "", label: t("model_choose") },
    ...(model && !models.includes(model) ? [model, ...models] : models).map((m) => ({
      value: m,
      label: m,
    })),
    { value: OTHER, label: t("model_other") },
  ]);

  async function loadProviders() {
    if (!session.can("provider.list")) return;
    providers = await client.call("provider.list");
  }

  async function loadModels() {
    const request = ++asked;
    models = [];
    failure = "";
    loading = false;
    // Without its key a provider lists nothing.
    if (!provider || missing || !session.can("provider.models")) return;
    loading = true;
    try {
      const list = await client.call("provider.models", { provider });
      if (request === asked) models = list;
    } catch (e) {
      if (request === asked) failure = errorText(e);
    }
    if (request === asked) loading = false;
  }

  async function start() {
    try {
      await loadProviders();
    } catch (e) {
      showError(e);
    }
    if (!provider && !disabled) {
      const name = defaultProvider(providers);
      if (name) onprovider(name);
    }
    await loadModels();
  }
  void start();

  function pick(name: string) {
    typing = false;
    replacing = false;
    key = "";
    onprovider(name);
    void loadModels();
  }

  async function saveKey() {
    if (!key.trim() || !current) return;
    saving = true;
    try {
      await client.call("provider.set_key", { provider: current.name, key: key.trim() });
      key = "";
      replacing = false;
      toasts.show(t("key_saved"), "ok");
      await loadProviders();
      await loadModels();
    } catch (e) {
      showError(e);
    }
    saving = false;
  }
</script>

{#if session.can("provider.list")}
  <div class="stack" data-invalid={providerError ? "" : undefined}>
    <Select
      label={t("provider")}
      {disabled}
      options={providerOptions}
      bind:value={() => provider, pick}
    />
    {#if providerError}
      <p class="bad" role="alert">{providerError}</p>
    {/if}
    <small class="muted">
      {providers.length === 0 && !provider ? t("provider_none") : t("provider_hint")}
    </small>
  </div>
{:else}
  <Input label={t("provider")} bind:value={provider} {disabled} error={providerError} autocomplete="off" />
{/if}

{#if current && !disabled && (missing || replacing)}
  {#if session.can("provider.set_key")}
    <div class="key stack">
      {#if missing}<p>{t("key_needed", { name: label(current.name) })}</p>{/if}
      <!-- Not a password of this site: keep password managers out of it. -->
      <Input
        label={t("key")}
        type="password"
        autocomplete="off"
        data-1p-ignore
        data-lpignore="true"
        spellcheck={false}
        hint={t("key_hint")}
        bind:value={key}
        onkeydown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            void saveKey();
          }
        }}
      />
      <div class="row">
        <Button variant="primary" busy={saving} disabled={!key.trim()} onclick={saveKey}>
          {t("key_save")}
        </Button>
      </div>
    </div>
  {:else if missing}
    <p class="key">{t("key_command", { name: label(current.name), id: current.name })}</p>
  {/if}
{/if}

{#if loading}
  <p class="row muted"><Spinner size={14} />{t("model_loading")}</p>
{:else if models.length > 0}
  <div data-invalid={error ? "" : undefined}>
    <Select
      label={t("model")}
      {disabled}
      options={modelOptions}
      bind:value={
        () => (typing ? OTHER : model),
        (v) => {
          typing = v === OTHER;
          model = typing ? "" : v;
        }
      }
    />
  </div>
{/if}

{#if !loading && (models.length === 0 || typing)}
  <Input
    label={models.length > 0 ? t("model_name") : t("model")}
    hint={failure ? t("model_no_list", { error: failure.replace(/\.$/, "") }) : t("model_no_listing")}
    mono
    bind:value={model}
    {disabled}
    {error}
    autocomplete="off"
    autocapitalize="off"
    spellcheck={false}
  />
{:else if error}
  <p class="bad" role="alert">{error}</p>
{/if}

{#if failure && !disabled}
  <div class="row">
    <Button small onclick={loadModels}>{t("retry")}</Button>
    {#if current?.key_env && current.has_key && !replacing && session.can("provider.set_key")}
      <Button small onclick={() => (replacing = true)}>{t("key_replace")}</Button>
    {/if}
  </div>
{/if}

<style>
  .stack {
    gap: var(--space-1);
  }
  .key {
    gap: var(--space-3);
    padding: var(--space-3);
    border: var(--hairline) solid var(--accent-border);
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
  }
  .bad {
    color: var(--danger-text);
    font-size: var(--text-xs);
  }
</style>
