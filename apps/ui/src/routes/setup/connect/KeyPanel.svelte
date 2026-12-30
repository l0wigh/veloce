<script lang="ts">
  // An API key: where to create it, the field, what the check says.
  import { onDestroy, untrack } from "svelte";
  import type { ProviderInfo } from "../../../lib/proto/ProviderInfo";
  import { client, session } from "../../../lib/stores";
  import { Button, Icon, Input, Notice, Spinner } from "../../../lib/ui";
  import { flow } from "../flow.svelte";
  import { focused } from "../focus";
  import Fold from "../Fold.svelte";
  import { net } from "../net.svelte";
  import { KeyForm } from "./key.svelte";
  import { t } from "./messages";
  import { keyPage, title } from "./providers";

  let { provider, ready = $bindable(false) }: { provider: ProviderInfo; ready?: boolean } = $props();

  const form = untrack(
    () => new KeyForm(client, provider.name, () => session.can("provider.check_key")),
  );
  onDestroy(() => form.dispose());

  let replacing = $state(false);
  let shown = $state(false);
  const connected = untrack(() => provider.has_key);
  const name = $derived(title(provider));
  const page = $derived(keyPage(provider));
  const entering = $derived(form.phase !== "saved" && (!connected || replacing));

  // Also ready while the replacement is not typed: the key before still serves.
  $effect(() => {
    ready = form.phase === "saved" || (connected && !form.key && !form.busy);
  });

  async function saveAndContinue() {
    if (await form.saveUnchecked()) flow.go("bot");
  }
</script>

{#if form.phase === "saved"}
  <div tabindex="-1" {@attach focused}>
    <Notice tone="ok" role="status">{t(form.verified ? "verified" : "saved")}</Notice>
  </div>
{:else if connected}
  <Notice tone="ok" role="status">{t("already", { name })}</Notice>
  {#if !replacing}
    <div><Button onclick={() => (replacing = true)}>{t("replace_key")}</Button></div>
  {/if}
{/if}

{#if entering}
  {#if page}
    <div>
      <Button href={page} target="_blank" rel="noopener noreferrer">
        {t("get_key", { name })}<span class="visually-hidden">{t("opens_tab")}</span>
      </Button>
    </div>
  {/if}
  <form
    class="stack"
    onsubmit={(e) => {
      e.preventDefault();
      if (net.ok) void form.submit();
    }}
  >
    <div class="field">
      <Input
        type={shown ? "text" : "password"}
        label={t("key_label")}
        autocomplete="off"
        autocapitalize="off"
        autocorrect="off"
        spellcheck={false}
        mono
        readonly={form.busy}
        bind:value={() => form.key, (v) => form.edit(String(v))}
      />
      <Button
        square
        aria-label={t(shown ? "hide_key" : "show_key")}
        aria-pressed={shown}
        title={t(shown ? "hide_key" : "show_key")}
        onclick={() => (shown = !shown)}
      >
        <Icon name="eye" />
      </Button>
    </div>
    {#if form.phase === "refused"}
      <Notice tone="danger" role="alert">{t("refused")}{connected ? ` ${t("refused_keep")}` : ""}</Notice>
    {:else if form.phase === "unreachable"}
      <Notice tone="danger" role="alert">{t("unreachable")}</Notice>
    {:else if form.phase === "unknown"}
      <Notice role="status">{t("unknown")}</Notice>
    {/if}
    {#if form.error}<Notice tone="danger" role="alert">{form.error}</Notice>{/if}
    {#if form.detail}
      <Fold title={t("detail")}><p class="detail">{form.detail}</p></Fold>
    {/if}
    {#if form.busy}
      <p class="row" role="status">
        <Spinner size={14} />{t(form.phase === "checking" ? "checking_key" : "saving_key")}
      </p>
    {/if}
    <div class="row">
      <Button
        type="submit"
        variant={connected && !form.key.trim() ? "standard" : "primary"}
        disabled={form.busy || !form.key.trim() || !net.ok}>
        {t("check")}
      </Button>
      {#if form.phase === "unknown"}
        <Button disabled={!net.ok} onclick={saveAndContinue}>{t("save_anyway")}</Button>
      {/if}
    </div>
  </form>
{/if}

<style>
  .field {
    display: flex;
    align-items: flex-end;
    gap: var(--space-2);
  }
  .row {
    flex-wrap: wrap;
  }
  .detail {
    overflow-wrap: anywhere;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
