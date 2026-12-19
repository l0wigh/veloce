<script lang="ts">
  // For someone who has never used an AI service: provider, access, model, bot.
  import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
  import { router } from "../../lib/router/router.svelte";
  import { bots, client, conversations, session } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, Card, errorText, Input, Logo, Notice, Page, Select, Spinner,
  } from "../../lib/ui";
  import { defaultModel, isKnown, keyState, label, sortProviders, toName } from "./helpers";
  import { TOOLS } from "../bots/form";
  import KeyNote from "./KeyNote.svelte";
  import { t } from "./messages";

  const STEPS = ["step_provider", "step_key", "step_model", "step_bot"] as const;
  /** Above this, a list of models gets a search field. */
  const LONG = 20;

  let step = $state(0);
  let providers = $state.raw<ProviderInfo[] | null>(null);
  let provider = $state.raw<ProviderInfo | null>(null);
  let key = $state("");
  let models = $state.raw<string[]>([]);
  let listFailed = $state("");
  let loading = $state(false);
  let picked = $state("");
  let typed = $state("");
  let search = $state("");
  let name = $state("atlas");
  let persona = $state(t("bot_persona_default"));
  let busy = $state(false);
  let error = $state("");
  let created = "";

  const supported = $derived(
    session.can("provider.list") &&
      session.can("provider.set_key") &&
      session.can("provider.models") &&
      session.can("bot.create"),
  );
  const model = $derived((picked || typed).trim());
  const botName = $derived(toName(name));
  const taken = $derived(bots.names.includes(botName) && botName !== created);
  const shown = $derived(
    models.filter((m) => m === picked || m.toLowerCase().includes(search.trim().toLowerCase())),
  );
  const options = $derived([
    ...shown.map((m) => ({ value: m, label: m })),
    { value: "", label: t("model_other") },
  ]);

  async function load() {
    error = "";
    try {
      providers = sortProviders(await client.call("provider.list"));
    } catch (e) {
      error = errorText(e);
    }
  }
  $effect(() => {
    if (supported) void load();
  });

  function choose(chosen: ProviderInfo) {
    provider = chosen;
    key = "";
    error = "";
    step = 1;
  }

  function back() {
    error = "";
    step -= 1;
  }

  async function giveAccess() {
    const chosen = provider!;
    busy = true;
    error = "";
    try {
      if (key.trim()) {
        await client.call("provider.set_key", { provider: chosen.name, key: key.trim() });
        provider = { ...chosen, has_key: true };
        key = "";
      }
      step = 2;
      void listModels(chosen.name);
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  async function listModels(of: string) {
    loading = true;
    listFailed = "";
    models = [];
    picked = typed = search = "";
    try {
      const list = await client.call("provider.models", { provider: of });
      if (provider?.name !== of) return;
      models = list;
    } catch (e) {
      if (provider?.name !== of) return;
      listFailed = errorText(e);
    }
    const suggested = defaultModel(of, models);
    if (models.length) picked = suggested;
    else typed = suggested;
    loading = false;
  }

  async function start() {
    busy = true;
    error = "";
    try {
      // A second try after a failed conversation must not create the bot again.
      if (created !== botName) {
        await bots.create(
          {
            name: botName,
            provider: provider!.name,
            model,
            persona: botName,
            max_tokens: null,
            tools: [...TOOLS],
            policy: "smart",
            can_create_bots: false,
            parent: null,
            context_window: null,
            light_model: null,
            reflect_every: null,
            judge_model: null,
          },
          persona.trim() || t("bot_persona_default"),
        );
        created = botName;
      }
      if (session.can("conversation.create")) {
        const conversation = await conversations.create(botName);
        router.navigate(`/c/${conversation.id}`);
      } else {
        router.navigate("/bots");
      }
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<Page title={t("setup_title")} back={bots.names.length ? "/settings" : undefined}>
  {#snippet leading()}<Logo size={28} />{/snippet}
  {#if !session.info}
    <div class="row"><Spinner /></div>
  {:else if !supported}
    <p>{t("unsupported")}</p>
  {:else}
    {#if step === 0}<p>{t("setup_intro")}</p>{/if}
    <div class="stack">
      <p class="muted">{t("step", { n: step + 1, total: STEPS.length })}</p>
      <h2>{t(STEPS[step])}</h2>
    </div>

    {#if step === 0}
      <p class="muted">{t("step_provider_help")}</p>
      {#if providers}
        <ul>
          {#each providers as p (p.name)}
            <li>
              <button type="button" onclick={() => choose(p)}>
                <strong>{label(p.name)}</strong>
                <span class="muted">
                  {isKnown(p.name)
                    ? t(`provider_${p.name}`)
                    : t("provider_custom", { url: p.base_url ?? p.kind })}
                </span>
              </button>
            </li>
          {/each}
        </ul>
      {:else if error}
        <Notice tone="danger" role="alert">
          {error}
          {#snippet action()}<Button small onclick={load}>{t("retry")}</Button>{/snippet}
        </Notice>
      {:else}
        <Spinner />
      {/if}
    {:else if provider}
      <Card>
        <form
          class="stack"
          onsubmit={(e) => {
            e.preventDefault();
            if (step === 1) void giveAccess();
            else if (step === 2) step = 3;
            else void start();
          }}
        >
          <strong>{label(provider.name)}</strong>

          {#if step === 1}
            {#if keyState(provider) === "saved" || keyState(provider) === "missing"}
              {#if isKnown(provider.name)}<p class="muted">{t(`provider_${provider.name}`)}</p>{/if}
              <Input
                type="password"
                label={t("key_label")}
                hint={provider.has_key ? t("key_saved_already") : t("key_hint")}
                autocomplete="off"
                autocapitalize="off"
                spellcheck={false}
                mono
                bind:value={key}
              />
            {:else}
              <KeyNote {provider} />
            {/if}
          {:else if step === 2}
            {#if loading}
              <div class="row"><Spinner /><span class="muted">{t("loading_models")}</span></div>
            {:else}
              {#if listFailed}
                <Notice tone="danger" role="alert">
                  {t("models_failed")}: {listFailed}
                  {#snippet action()}<Button small onclick={() => listModels(provider!.name)}>{t("retry")}</Button>{/snippet}
                </Notice>
              {:else if !models.length}
                <p>{t("no_models")}</p>
                {#if provider.name === "ollama"}<KeyNote {provider} />{/if}
              {:else}
                <p class="muted">{t("step_model_help")}</p>
                {#if models.length > LONG}
                  <Input type="search" label={t("model_search")} bind:value={search} />
                {/if}
                <Select label={t("model")} {options} bind:value={picked} />
              {/if}
              {#if !picked}
                <Input label={t("model_name")} autocapitalize="off" mono bind:value={typed} />
              {/if}
            {/if}
          {:else}
            <div class="row">
              <BotFrame size="lg" bot={botName || "?"}><Avatar bot={botName || "?"} size={28} /></BotFrame>
              <div class="grow">
                <Input
                  label={t("bot_name")}
                  maxlength={40}
                  autocapitalize="off"
                  bind:value={name}
                  error={taken ? t("bot_name_taken") : undefined}
                  hint={botName && botName !== name
                    ? t("bot_name_hint", { name: botName })
                    : t("bot_name_rule")}
                />
              </div>
            </div>
            <Input multiline rows={3} label={t("bot_persona")} bind:value={persona} />
            <p class="muted">{t("bot_powers")}</p>
          {/if}

          {#if error}<Notice tone="danger" role="alert">{error}</Notice>{/if}

          <div class="row actions">
            <Button onclick={back}>{t("previous")}</Button>
            {#if step === 1}
              <Button
                type="submit"
                variant="primary"
                {busy}
                disabled={keyState(provider) === "missing" && !key.trim()}>{t("next")}</Button
              >
            {:else if step === 2}
              <Button type="submit" variant="primary" disabled={loading || !model}>{t("next")}</Button>
            {:else}
              <Button type="submit" variant="primary" {busy} disabled={!botName || taken}>
                {t("start")}
              </Button>
            {/if}
          </div>
        </form>
      </Card>
    {/if}
  {/if}

  <p><a class="skip" href="/" onclick={router.follow}>{t("skip")}</a></p>
</Page>

<style>
  .skip {
    display: inline-flex;
    align-items: center;
    min-height: var(--touch-target);
  }
  ul {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(var(--tile-lg), 1fr));
    gap: var(--space-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
  }
  li button {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    width: 100%;
    padding: var(--space-4);
    border: var(--hairline) solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--surface-1);
    text-align: left;
    cursor: pointer;
  }
  @media (hover: hover) and (pointer: fine) {
    li button:hover {
      border-color: var(--accent);
    }
  }
  .actions {
    justify-content: space-between;
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
</style>
