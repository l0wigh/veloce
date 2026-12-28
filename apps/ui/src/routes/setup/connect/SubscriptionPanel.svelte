<script lang="ts">
  // A subscription: the program to install, then the sign-in on the page of the provider.
  import { onDestroy, untrack } from "svelte";
  import type { ProviderInfo } from "../../../lib/proto/ProviderInfo";
  import type { ProviderStatus } from "../../../lib/proto/ProviderStatus";
  import { client, session } from "../../../lib/stores";
  import { Button, CopyButton, Input, Notice, Spinner } from "../../../lib/ui";
  import { flow } from "../flow.svelte";
  import { focused } from "../focus";
  import Fold from "../Fold.svelte";
  import { t as common } from "../messages";
  import { net } from "../net.svelte";
  import { Installer } from "./installer.svelte";
  import { t } from "./messages";
  import { title } from "./providers";
  import { SignInFlow } from "./signin.svelte";

  let {
    provider,
    status,
    reload,
    ready = $bindable(false),
  }: {
    provider: ProviderInfo;
    status: ProviderStatus;
    /** Reads `providers.status` again. */
    reload: () => void;
    ready?: boolean;
  } = $props();

  const installer = untrack(() => new Installer(client, provider.name, () => reload()));
  const signin = untrack(
    () =>
      new SignInFlow(client, provider.name, {
        done: () => reload(),
        programMissing: () => reload(),
        over: () => reload(),
      }),
  );
  signin.resume();
  onDestroy(() => {
    installer.dispose();
    signin.dispose();
  });
  $effect(() => {
    if (status.installing) untrack(() => installer.follow());
  });

  let code = $state("");

  const name = $derived(title(provider));
  const claude = $derived(provider.kind === "claude-code");
  const maker = $derived(claude ? "Anthropic" : "Mistral");
  const step = $derived(signin.step);
  const done = $derived(step?.phase === "done" || status.state === "connected");
  const missing = $derived(
    installer.running || (status.state === "program_missing" && !installer.done),
  );
  const failure = $derived(step?.phase === "failed" ? step : null);

  $effect(() => {
    ready = done;
  });
  // A code belongs to one link.
  $effect(() => {
    if (!signin.active) code = "";
  });

  function start() {
    code = "";
    void signin.start();
  }
</script>

{#snippet detail(text: string)}
  <Fold title={t("detail")}><p class="detail">{text}</p></Fold>
{/snippet}

{#snippet other()}
  <Button onclick={() => flow.go("choose")}>{t("other_ai")}</Button>
{/snippet}

{#if step?.phase === "done"}
  <div tabindex="-1" {@attach focused}>
    <Notice tone="ok" role="status">{t("connected", { name })}</Notice>
  </div>
{:else if done}
  <Notice tone="ok" role="status">{t("connected", { name })}</Notice>
{:else if missing}
  {#if installer.running}
    <p class="row" role="status"><Spinner size={14} />{t("installing")}</p>
  {:else}
    <p>{t("install_text", { maker })}</p>
    {#if installer.failed}
      <Notice tone="danger" role="alert">{t("install_failed")}</Notice>
      {#if installer.failed.detail}{@render detail(installer.failed.detail)}{/if}
    {/if}
    <div class="row">
      <Button variant="primary" disabled={!net.ok} onclick={() => installer.install()}>
        {installer.failed ? common("retry") : t("install")}
      </Button>
      {#if installer.failed}{@render other()}{/if}
    </div>
  {/if}
  {#if installer.log.length}
    <Fold title={common("log")}>
      <pre>{installer.log.join("\n")}</pre>
    </Fold>
  {/if}
{:else if !status.sign_in || !session.can("signin.start")}
  <Notice>{status.sign_in ? common("unsupported") : t("no_sign_in")}</Notice>
  <div>{@render other()}</div>
{:else if failure || signin.over}
  <div tabindex="-1" {@attach focused}>
  <Notice tone="danger" role="alert">
    {failure ? t(`failed_${failure.reason}`) : t("over")}
  </Notice>
  </div>
  {#if failure?.detail}{@render detail(failure.detail)}{/if}
  <div class="row">
    <Button variant="primary" disabled={!net.ok || signin.starting} onclick={start}>
      {#if failure?.reason === "code_refused"}
        {t("new_link")}
      {:else if failure?.reason === "expired"}
        {t(claude ? "new_link" : "new_code")}
      {:else}
        {common("retry")}
      {/if}
    </Button>
    {@render other()}
  </div>
{:else if step?.phase === "waiting"}
  {#if step.user_code}
    <div class="card stack">
      <span class="muted">{t("your_code")}</span>
      <strong class="code">{step.user_code}</strong>
      <div><CopyButton text={step.user_code} /></div>
      <p>{t("mistral_open")}</p>
    </div>
  {/if}
  <div class="stack" tabindex="-1" {@attach focused}>
    {#if step.wants_code}<h2>{t("step_open")}</h2>{/if}
    <Button variant={code.trim() ? "standard" : "primary"} block href={step.url} target="_blank" rel="noopener noreferrer">
      {t("open", { name })}<span class="visually-hidden">{t("opens_tab")}</span>
    </Button>
  </div>
  {#if step.wants_code}
    <form
      class="stack"
      onsubmit={(e) => {
        e.preventDefault();
        if (net.ok) void signin.code(code);
      }}
    >
      <h2>{t("step_code", { name })}</h2>
      <Input
        label={t("code_label", { name })}
        autocomplete="off"
        autocapitalize="off"
        autocorrect="off"
        spellcheck={false}
        mono
        bind:value={code}
      />
      <div>
        <Button type="submit" variant={code.trim() ? "primary" : "standard"} busy={signin.sending} disabled={!code.trim() || !net.ok}>
          {t("validate")}
        </Button>
      </div>
    </form>
  {:else}
    <p class="row" role="status"><Spinner size={14} />{t("waiting")}</p>
  {/if}
  {#if signin.error}<Notice tone="danger" role="alert">{signin.error}</Notice>{/if}
{:else if step || signin.starting}
  <p class="row" role="status">
    <Spinner size={14} />{t(step?.phase === "checking" ? "checking" : "signin_starting")}
  </p>
{:else}
  {#if status.state === "broken"}
    <Notice tone="danger" role="alert">{t("broken")}</Notice>
    {#if status.detail}{@render detail(status.detail)}{/if}
  {/if}
  <p>{t("sign_in_text", { name })}</p>
  {#if signin.error}<Notice tone="danger" role="alert">{signin.error}</Notice>{/if}
  <div class="row">
    <Button variant="primary" disabled={!net.ok} onclick={start}>
      {signin.error ? common("retry") : t("sign_in", { name })}
    </Button>
    {#if signin.error || status.state === "broken"}{@render other()}{/if}
  </div>
{/if}

<style>
  .row {
    flex-wrap: wrap;
  }
  h2 {
    font-size: var(--text-key);
    font-weight: 600;
  }
  .card {
    padding: var(--space-4);
    border: var(--hairline) solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    text-align: center;
  }
  .code {
    font-family: var(--font-mono);
    font-size: 28px;
    letter-spacing: 0.08em;
    overflow-wrap: anywhere;
    user-select: all;
  }
  .detail {
    overflow-wrap: anywhere;
  }
  pre {
    max-height: 12rem;
    overflow: auto;
    margin: 0;
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--surface-2);
    font-size: var(--text-sm);
    white-space: pre-wrap;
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
