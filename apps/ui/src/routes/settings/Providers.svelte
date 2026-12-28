<script lang="ts">
  import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
  import type { ProviderStatus } from "../../lib/proto/ProviderStatus";
  import { client, session } from "../../lib/stores";
  import {
    Button, Card, Chip, confirm, errorText, Input, Modal, Notice, Select, showError, Spinner, toasts,
  } from "../../lib/ui";
  import {
    allowanceNotice, keepLines, keyState, keyVariable, label, sortProviders, stateTone, toName,
  } from "./helpers";
  import KeyNote from "./KeyNote.svelte";
  import SettingsPage from "./SettingsPage.svelte";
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

  /** Where each provider stands: connected or not, program installed or not. */
  let statuses = $state.raw<ProviderStatus[]>([]);
  /** The provider whose program is being installed here: from the click to the end. */
  let starting = $state("");
  /** The provider the log and the result below are about. */
  let target = $state("");
  let log = $state.raw<string[]>([]);
  let installed = $state(false);
  let installError = $state("");
  /** One installation at a time, whatever the program. */
  const busyInstalling = $derived(!!starting || statuses.some((s) => s.installing));
  const installingOf = (name: string) => starting === name || !!statusOf(name)?.installing;
  /** Maker of the installer of each subscription program. */
  const MAKERS: Record<string, string> = { "claude-code": "Anthropic", "mistral-vibe": "Mistral" };
  const statusOf = (name: string) => statuses.find((s) => s.name === name);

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

  async function loadStatus() {
    if (!session.can("providers.status")) return;
    // The badge is a bonus: without it, the card is as it was.
    statuses = await client.call("providers.status").catch(() => statuses);
  }
  $effect(() => {
    void loadStatus();
  });

  // The allowance of Vibe is read in the background: it comes with a later call.
  let waits = 0;
  $effect(() => {
    const waiting = statuses.some((s) => s.kind === "mistral-vibe" && s.state === "connected" && !s.allowance);
    if (!waiting || waits >= 6) return;
    const timer = setTimeout(() => {
      waits += 1;
      void loadStatus();
    }, 6000);
    return () => clearTimeout(timer);
  });

  // The installer's lines and its end come as notifications.
  $effect(() =>
    client.onNotification((n) => {
      if (n.method !== "providers.install") return;
      target = n.params.provider;
      log = keepLines(log, n.params.text);
      if (n.params.phase === "line") return;
      starting = "";
      installed = n.params.phase === "done";
      installError = installed ? "" : n.params.text;
      void loadStatus();
    }),
  );

  // A notification can be missed (a slow connection): the server knows.
  $effect(() => {
    if (!starting) return;
    const timer = setInterval(async () => {
      await loadStatus();
      if (!statuses.some((s) => s.installing)) starting = "";
    }, 3000);
    return () => clearInterval(timer);
  });

  async function install(provider: ProviderInfo) {
    installError = "";
    installed = false;
    log = [];
    target = provider.name;
    starting = provider.name;
    try {
      await client.call("providers.install", { provider: provider.name });
    } catch (e) {
      starting = "";
      installError = errorText(e);
    }
  }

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
      await Promise.all([load(), loadStatus()]);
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
    await Promise.all([load(), loadStatus()]);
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
    {#if error}<Notice tone="danger" role="alert">{error}</Notice>{/if}
  </form>
{/snippet}

<SettingsPage title={t("providers")}>
  <p class="muted">{t("providers_help")}</p>
  {#if !session.can("provider.list")}
    {#if session.info}<p>{t("unsupported")}</p>{/if}
  {:else if failed}
    <Notice tone="danger" role="alert">
      {failed}
      {#snippet action()}<Button small onclick={load}>{t("retry")}</Button>{/snippet}
    </Notice>
  {:else if !providers}
    <Spinner />
  {:else}
    {#each providers as p (p.name)}
      {@const state = keyState(p)}
      {@const status = statusOf(p.name)}
      <Card>
        <div class="row">
          <strong class="grow">{label(p.name)}</strong>
          {#if status}
            <Chip tone={stateTone(status.state)}>{t(`status_${status.state}`)}</Chip>
          {:else}
            <Chip tone={state === "saved" ? "ok" : "neutral"}>{t(`state_${state}`)}</Chip>
          {/if}
        </div>
        {#if !p.builtin && p.base_url}<p class="muted mono url">{p.base_url}</p>{/if}
        {#if state === "subscription" && (status?.state === "program_missing" || installingOf(p.name))}
          <div class="stack">
            <p>{t("program_missing", { program: status?.program ?? p.name, maker: MAKERS[p.kind] ?? p.name })}</p>
            {#if session.can("providers.install")}
              <div>
                <Button
                  small
                  variant="primary"
                  busy={installingOf(p.name)}
                  disabled={busyInstalling}
                  onclick={() => install(p)}
                >
                  {installingOf(p.name) ? t("program_installing") : t("program_install")}
                </Button>
              </div>
            {/if}
          </div>
        {:else if state === "subscription" && status?.state === "connected"}
          {#if status.version}<p class="muted">{t("status_version", { version: status.version })}</p>{/if}
          {#if status.allowance}
            {@const allowance = status.allowance}
            {@const notice = allowanceNotice(allowance)}
            <p>
              {allowance.resets
                ? t("allowance_resets", { used: allowance.used_percent, date: allowance.resets })
                : t("allowance_used", { used: allowance.used_percent })}
            </p>
            {#if notice === "billed"}
              <Notice>{t("allowance_billed")}</Notice>
            {:else if notice === "empty"}
              <Notice tone="danger" role="alert">{t("allowance_empty")}</Notice>
            {/if}
          {/if}
        {:else if state === "subscription"}
          <div class="stack"><KeyNote provider={p} /></div>
        {/if}
        {#if state === "subscription" && target === p.name && installed && !installingOf(p.name)}
          <Notice tone="ok">{t("program_install_done", { name: label(p.name) })}</Notice>
        {/if}
        {#if state === "subscription" && target === p.name && installError}
          <Notice tone="danger" role="alert">{t("program_install_failed", { error: installError })}</Notice>
        {/if}
        {#if state === "subscription" && target === p.name && log.length && (installingOf(p.name) || installError)}
          <pre class="log mono" aria-label={t("program_install_log")}>{log.join("\n")}</pre>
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
</SettingsPage>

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
  .log {
    max-height: 12rem;
    overflow: auto;
    margin: var(--space-3) 0 0;
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    font-size: var(--text-sm, 0.85rem);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .actions {
    margin-top: var(--space-3);
  }
</style>
