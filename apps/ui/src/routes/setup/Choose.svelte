<script lang="ts">
  // Which AI.
  import type { LocalProvider } from "../../lib/proto/LocalProvider";
  import type { ProviderInfo } from "../../lib/proto/ProviderInfo";
  import type { ProviderStatus } from "../../lib/proto/ProviderStatus";
  import { client, session } from "../../lib/stores";
  import { Button, Chip, errorText, Notice, Spinner } from "../../lib/ui";
  import ChoiceCard from "./ChoiceCard.svelte";
  import CustomForm from "./connect/CustomForm.svelte";
  import { t } from "./connect/messages";
  import { costOf, families, stateOf, title, type State } from "./connect/providers";
  import { flow } from "./flow.svelte";
  import Fold from "./Fold.svelte";
  import { t as common } from "./messages";
  import StepLayout from "./StepLayout.svelte";

  let providers = $state.raw<ProviderInfo[] | null>(null);
  let statuses = $state.raw<ProviderStatus[]>([]);
  let local = $state.raw<LocalProvider[]>([]);
  let failed = $state("");
  let attempt = $state(0);
  let adding = $state(false);

  $effect(() => {
    void attempt;
    let gone = false;
    failed = "";
    client.call("provider.list").then(
      (all) => !gone && (providers = all),
      (e) => !gone && (failed = errorText(e)),
    );
    // Slower, and a bonus: the cards do not wait for them.
    client.call("providers.status").then(
      (all) => !gone && (statuses = all),
      () => {},
    );
    if (session.can("provider.local")) {
      client.call("provider.local").then(
        (all) => !gone && (local = all),
        () => {},
      );
    }
    return () => (gone = true);
  });

  const found = $derived(families(providers ?? [], statuses, local));

  const TONES: Partial<Record<State, "ok">> = { connected: "ok", detected: "ok" };
</script>

{#snippet card(p: ProviderInfo)}
  {@const isLocal = found.local.includes(p)}
  {@const state = stateOf(p, statuses.find((s) => s.name === p.name), isLocal)}
  <ChoiceCard
    title={title(p)}
    text={t(`cost_${costOf(p, isLocal)}`)}
    selected={flow.saved.provider === p.name}
    onclick={() => flow.choose(p.name)}
  >
    {#snippet meta()}
      {#if state}<Chip tone={TONES[state] ?? "neutral"}>{t(`state_${state}`)}</Chip>{/if}
    {/snippet}
  </ChoiceCard>
{/snippet}

{#snippet family(name: "subscription" | "api" | "local", list: ProviderInfo[])}
  {#if list.length}
    <section aria-labelledby="family-{name}">
      <div class="family">
        <h2 id="family-{name}">{t(`family_${name}`)}</h2>
        <span class="muted">{t(`family_${name}_note`)}</span>
      </div>
      <div class="grid">
        {#each list as p (p.name)}{@render card(p)}{/each}
      </div>
    </section>
  {/if}
{/snippet}

<StepLayout title={t("choose_title")} lead={t("choose_lead")} back="welcome">
  {#if failed}
    <Notice tone="danger" role="alert">
      {failed}
      {#snippet action()}<Button small onclick={() => attempt++}>{common("retry")}</Button>{/snippet}
    </Notice>
  {:else if !providers}
    <Spinner label={t("loading")} />
  {:else}
    <Fold title={t("help")}>
      <p>{t("help_subscription")}</p>
      <p>{t("help_api")}</p>
      {#if found.local.length}<p>{t("help_local")}</p>{/if}
    </Fold>
    {@render family("subscription", found.subscription)}
    {@render family("api", found.api)}
    {@render family("local", found.local)}
    <Fold title={t("others")}>
      <div class="grid">
        {#each found.others as p (p.name)}{@render card(p)}{/each}
        {#if session.can("provider.add")}
          <ChoiceCard
            title={t("other_service")}
            text={t("other_service_text")}
            selected={adding}
            expanded={adding}
            onclick={() => (adding = !adding)}
          />
        {/if}
      </div>
      {#if adding}<CustomForm names={providers.map((p) => p.name)} />{/if}
    </Fold>
  {/if}
</StepLayout>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .family {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-1) var(--space-3);
  }
  h2 {
    font-size: var(--text-key);
    font-weight: 600;
  }
  .family span {
    font-size: var(--text-xs);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: var(--space-2);
  }
</style>
