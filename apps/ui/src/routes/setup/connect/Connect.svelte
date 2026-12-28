<script lang="ts">
  // Connects the chosen provider.
  import type { LocalProvider } from "../../../lib/proto/LocalProvider";
  import type { ProviderInfo } from "../../../lib/proto/ProviderInfo";
  import type { ProviderStatus } from "../../../lib/proto/ProviderStatus";
  import { client, session } from "../../../lib/stores";
  import { Button, errorText, Notice, Spinner } from "../../../lib/ui";
  import { isSubscription } from "../../settings/helpers";
  import ChoiceCard from "../ChoiceCard.svelte";
  import { flow } from "../flow.svelte";
  import { arrows } from "../focus";
  import { t as common } from "../messages";
  import StepLayout from "../StepLayout.svelte";
  import KeyPanel from "./KeyPanel.svelte";
  import { t } from "./messages";
  import { title } from "./providers";
  import SubscriptionPanel from "./SubscriptionPanel.svelte";

  const chosen = flow.saved.provider;

  let provider = $state.raw<ProviderInfo | null>(null);
  let status = $state.raw<ProviderStatus | null>(null);
  let local = $state.raw<LocalProvider[] | null>(null);
  let failed = $state("");
  let attempt = $state(0);
  /** Said by the panel of the provider. */
  let panelReady = $state(false);
  let gone = false;
  /** Only the last reading of the status counts. */
  let reading = 0;

  async function loadStatus() {
    const turn = ++reading;
    try {
      const all = await client.call("providers.status");
      if (gone || turn !== reading) return;
      status = all.find((s) => s.name === chosen) ?? null;
      if (!status) flow.set({ provider: "", step: "choose" });
    } catch (e) {
      // With a status already shown, it stays as it was.
      if (!gone && turn === reading && !status) failed = errorText(e);
    }
  }

  async function load() {
    failed = "";
    try {
      const [all, running] = await Promise.all([
        client.call("provider.list"),
        session.can("provider.local") ? client.call("provider.local").catch(() => []) : [],
      ]);
      if (gone) return;
      const found = all.find((p) => p.name === chosen && p.kind !== "mock");
      // Removed meanwhile: back to the choice.
      if (!found) return flow.set({ provider: "", step: "choose" });
      local = running;
      provider = found;
      if (isSubscription(found.kind)) await loadStatus();
    } catch (e) {
      if (!gone) failed = errorText(e);
    }
  }

  $effect(() => {
    void attempt;
    gone = false;
    void load();
    return () => (gone = true);
  });

  const subscription = $derived(!!provider && isSubscription(provider.kind));
  const models = $derived(local?.find((l) => l.provider === chosen)?.models ?? []);
  /** A built-in provider without key is only there when it runs. */
  const silent = $derived(
    !!provider && !subscription && !provider.key_env && provider.builtin && !models.length,
  );
  const keyless = $derived(!!provider && !subscription && (!provider.key_env || !!models.length));
  const ready = $derived(keyless ? !silent : panelReady);
  const model = $derived(
    models.includes(flow.saved.draft.model ?? "") ? flow.saved.draft.model : models[0],
  );

  function next() {
    if (model) flow.draft({ model });
    flow.go("bot");
  }

  const heading = $derived.by(() => {
    if (!provider) return t("loading");
    if (keyless) return title(provider);
    return t(subscription ? "subscription_title" : "api_title", { name: title(provider) });
  });
</script>

<StepLayout
  title={heading}
  lead={!provider || keyless ? undefined : t(subscription ? "subscription_lead" : "api_lead")}
  narrow
  back="choose"
  onnext={next}
  disabled={!ready}
>
  {#if failed}
    <Notice tone="danger" role="alert">
      {failed}
      {#snippet action()}<Button small onclick={() => attempt++}>{common("retry")}</Button>{/snippet}
    </Notice>
  {:else if !provider || (subscription && !status)}
    <Spinner label={t("loading")} />
  {:else if silent}
    <Notice tone="danger" role="alert">{t("local_silent")}</Notice>
    <div class="row">
      <Button variant="primary" onclick={() => attempt++}>{common("retry")}</Button>
      <Button onclick={() => flow.go("choose")}>{t("other_ai")}</Button>
    </div>
  {:else if models.length}
    <Notice tone="ok" role="status">{t("local_ready", { name: title(provider) })}</Notice>
    <div class="stack" role="radiogroup" aria-label={t("local_models")} {@attach arrows}>
      {#each models as name (name)}
        <ChoiceCard
          title={name}
          radio
          selected={model === name}
          onclick={() => flow.draft({ model: name })}
        />
      {/each}
    </div>
  {:else if keyless}
    <Notice tone="ok" role="status">{t("no_key_ready", { name: title(provider) })}</Notice>
  {:else if subscription && status}
    <SubscriptionPanel {provider} {status} reload={loadStatus} bind:ready={panelReady} />
  {:else}
    <KeyPanel {provider} bind:ready={panelReady} />
  {/if}
</StepLayout>

<style>
  .row {
    flex-wrap: wrap;
  }
</style>
