<script module lang="ts">
  // The provider whose model name was typed by hand: kept when coming back.
  let typedFor = "";
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import { client } from "../../../lib/stores";
  import { Button, Card, errorText, Input, Notice, Select, Spinner } from "../../../lib/ui";
  import { flow } from "../flow.svelte";
  import { t as shared } from "../messages";
  import { chosenModel } from "./logic";
  import { t } from "./messages";

  /** Above this, a list of models gets a search field. */
  const LONG = 20;
  const OTHER = "\0other";

  // `model`: what will be used, empty while unknown.
  let { model = $bindable("") }: { model?: string } = $props();

  const provider = untrack(() => flow.saved.provider);
  let models = $state.raw<string[]>([]);
  let loading = $state(true);
  let failure = $state("");
  let open = $state(false);
  let typing = $state(typedFor === provider && !!untrack(() => flow.saved.draft.model));
  let search = $state("");

  const chosen = $derived(chosenModel(provider, flow.saved.draft.model, models, typing));
  $effect(() => {
    model = loading ? "" : chosen.trim();
  });

  const options = $derived([
    ...models
      .filter((m) => m === chosen || m.toLowerCase().includes(search.trim().toLowerCase()))
      .map((m) => ({ value: m, label: m })),
    { value: OTHER, label: t("other") },
  ]);

  async function load() {
    loading = true;
    failure = "";
    try {
      models = await client.call("provider.models", { provider });
    } catch (e) {
      models = [];
      failure = errorText(e).replace(/\.$/, "");
    }
    loading = false;
  }
  void load();

  function write(name: string) {
    typedFor = provider;
    flow.draft({ model: name });
  }

  function pick(value: string) {
    typing = value === OTHER;
    typedFor = typing ? provider : "";
    flow.draft({ model: typing ? "" : value });
  }
</script>

<Card>
  <div class="stack">
    {#if loading}
      <p class="row muted" role="status"><Spinner size={14} />{t("loading")}</p>
    {:else if models.length === 0}
      <Notice tone="danger" role="alert">
        {failure ? t("no_list", { error: failure }) : t("empty_list")}
        {#snippet action()}<Button small onclick={load}>{shared("retry")}</Button>{/snippet}
      </Notice>
      <Input
        label={t("model_name")}
        mono
        autocomplete="off"
        autocapitalize="off"
        spellcheck={false}
        bind:value={() => chosen, (v) => write(String(v))}
      />
    {:else}
      <div class="head">
        <div class="current">
          <span class="muted">{t("model")}</span>
          <strong>{chosen || "…"}</strong>
        </div>
        <Button small aria-expanded={open} onclick={() => (open = !open)}>{t("change")}</Button>
      </div>
      {#if open}
        {#if models.length > LONG}
          <Input type="search" label={t("search")} bind:value={search} />
        {/if}
        <Select label={t("model")} {options} bind:value={() => (typing ? OTHER : chosen), pick} />
      {/if}
      {#if typing}
        <Input
          label={t("model_name")}
          mono
          autocomplete="off"
          autocapitalize="off"
          spellcheck={false}
          bind:value={() => chosen, (v) => write(String(v))}
        />
      {/if}
    {/if}
  </div>
</Card>

<style>
  .head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }
  .current {
    display: flex;
    flex-direction: column;
    min-width: 0;
    overflow-wrap: anywhere;
  }
</style>
