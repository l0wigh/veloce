<script lang="ts">
  import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
  import { client, session } from "../../lib/stores";
  import {
    Button,
    Card,
    Chip,
    confirm,
    errorText,
    Input,
    Modal,
    Select,
    showError,
    Spinner,
    toasts,
  } from "../../lib/ui";
  import { keyState, keyVariable, label, sortProviders, toName } from "./helpers";
  import KeyNote from "./KeyNote.svelte";
  import { t } from "./messages";

  let providers = $state.raw<ProviderInfo[] | null>(null);
  let failed = $state("");
  /** The open window: the key of a provider, or a new provider. */
  let editing = $state.raw<ProviderInfo | null>(null);
  let adding = $state(false);
  let key = $state("");
  let name = $state("");
  let url = $state("");
  let kind = $state<"openai" | "anthropic" | "gemini">("openai");
  let busy = $state(false);
  let error = $state("");

  const newName = $derived(toName(name));
  const taken = $derived(!!providers?.some((p) => p.name === newName));
  const goodUrl = $derived(/^https?:\/\/[^/\s]+\S*$/.test(url.trim()));
  const kinds = $derived(
    (["openai", "anthropic", "gemini"] as const).map((k) => ({ value: k, label: t(`kind_${k}`) })),
  );

  async function load() {
    failed = "";
    try {
      providers = sortProviders(await client.call("provider.list"));
    } catch (e) {
      failed = errorText(e);
    }
  }
  $effect(() => {
    if (session.can("provider.list")) void load();
  });

  function open(provider: ProviderInfo | null) {
    editing = provider;
    adding = !provider;
    key = name = url = error = "";
    kind = "openai";
  }

  function close() {
    editing = null;
    adding = false;
    key = "";
  }

  async function save() {
    busy = true;
    error = "";
    try {
      if (editing) {
        await client.call("provider.set_key", { provider: editing.name, key: key.trim() });
      } else {
        const secret = key.trim();
        await client.call("provider.add", {
          name: newName,
          kind,
          base_url: url.trim(),
          key_env: secret ? keyVariable(newName) : undefined,
        });
        if (secret) await client.call("provider.set_key", { provider: newName, key: secret });
      }
      if (key.trim()) toasts.show(t("key_saved"), "ok");
      close();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
      // Also after a failure: the provider may have been added without its key.
      await load();
    }
  }

  async function remove(provider: ProviderInfo) {
    const ok = await confirm({
      title: t("remove_title", { name: provider.name }),
      message: t("remove_text"),
      confirmLabel: t("remove"),
      danger: true,
    });
    if (!ok) return;
    await client.call("provider.remove", { provider: provider.name }).catch(showError);
    await load();
  }
</script>

{#snippet fields()}
  <form
    id="provider-form"
    class="stack"
    onsubmit={(e) => {
      e.preventDefault();
      void save();
    }}
  >
    {#if adding}
      <Input
        label={t("custom_name")}
        autocapitalize="off"
        bind:value={name}
        error={taken ? t("custom_taken") : undefined}
        hint={newName && newName !== name ? t("bot_name_hint", { name: newName }) : t("bot_name_rule")}
      />
      <Input
        type="url"
        label={t("custom_url")}
        autocapitalize="off"
        bind:value={url}
        error={url && !goodUrl ? t("custom_url_bad") : undefined}
        hint={t("custom_url_hint")}
      />
      <Select label={t("custom_kind")} options={kinds} bind:value={kind} />
    {/if}
    <Input
      type="password"
      label={adding ? t("custom_key") : t("key_label")}
      hint={t("key_hint")}
      autocomplete="off"
      autocapitalize="off"
      spellcheck={false}
      mono
      bind:value={key}
    />
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </form>
{/snippet}

<section class="stack">
  <h2>{t("providers")}</h2>
  <p class="muted">{t("providers_help")}</p>
  {#if !session.can("provider.list")}
    {#if session.info}<p>{t("unsupported")}</p>{/if}
  {:else if failed}
    <p class="error" role="alert">{failed}</p>
    <div><Button onclick={load}>{t("retry")}</Button></div>
  {:else if !providers}
    <Spinner />
  {:else}
    {#each providers as p (p.name)}
      {@const state = keyState(p)}
      <Card>
        <div class="row">
          <strong class="grow">{label(p.name)}</strong>
          <Chip tone={state === "saved" ? "ok" : "neutral"}>{t(`state_${state}`)}</Chip>
        </div>
        {#if !p.builtin && p.base_url}<p class="muted mono url">{p.base_url}</p>{/if}
        {#if state === "subscription"}
          <div class="stack"><KeyNote provider={p} /></div>
        {/if}
        {#if ((state === "saved" || state === "missing") && session.can("provider.set_key")) || (!p.builtin && session.can("provider.remove"))}
          <div class="row actions">
            {#if (state === "saved" || state === "missing") && session.can("provider.set_key")}
              <Button small onclick={() => open(p)}>
                {t(state === "saved" ? "replace_key" : "add_key")}
              </Button>
            {/if}
            {#if !p.builtin && session.can("provider.remove")}
              <Button small variant="danger" onclick={() => remove(p)}>{t("remove")}</Button>
            {/if}
          </div>
        {/if}
      </Card>
    {/each}
    {#if session.can("provider.add")}
      <div><Button onclick={() => open(null)}>{t("add_provider")}</Button></div>
    {/if}
  {/if}
</section>

{#if editing || adding}
  <Modal title={editing ? t("key_of", { name: label(editing.name) }) : t("add_provider")} onclose={close}>
    {@render fields()}
    {#snippet actions()}
      <Button
        type="submit"
        form="provider-form"
        variant="primary"
        {busy}
        disabled={adding ? !newName || taken || !goodUrl : !key.trim()}
      >
        {t("save")}
      </Button>
    {/snippet}
  </Modal>
{/if}

<style>
  .grow {
    flex: 1;
  }
  .url {
    overflow-wrap: anywhere;
  }
  .actions {
    margin-top: var(--v-space-3);
  }
  .error {
    color: var(--v-danger);
  }
</style>
