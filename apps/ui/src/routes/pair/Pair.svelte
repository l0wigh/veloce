<script module lang="ts">
  import { takeSecret } from "./logic";

  // Taken as soon as the page loads, so that the secret leaves the address bar
  // at once; used by the screen if this browser turns out not to be paired.
  let fromLink = takeSecret(location, history);
  const loadedAt = Date.now();
</script>

<script lang="ts">
  import { session } from "../../lib/stores";
  import Button from "../../lib/ui/Button.svelte";
  import Card from "../../lib/ui/Card.svelte";
  import Logo from "../../lib/ui/Logo.svelte";
  import Input from "../../lib/ui/Input.svelte";
  import Page from "../../lib/ui/Page.svelte";
  import Spinner from "../../lib/ui/Spinner.svelte";
  import InstallHint from "./InstallHint.svelte";
  import {
    formatCode,
    PAIRING_SECONDS,
    pairFailure,
    secretFromInput,
    type PairFailure,
  } from "./logic";
  import { t } from "./messages";

  let code = $state("");
  let busy = $state(false);
  let linking = $state(false);
  let failure = $state<PairFailure | null>(null);
  let incomplete = $state(false);
  /** The secret of a link that could not be sent: worth another try. */
  let retry = $state<string | null>(null);

  async function connect(secret: string, link = false) {
    busy = true;
    linking = link;
    failure = null;
    incomplete = false;
    retry = null;
    try {
      await session.pair(secret);
    } catch (e) {
      failure = pairFailure(e);
      if (link && (failure === "offline" || failure === "failed")) retry = secret;
    } finally {
      busy = false;
      linking = false;
    }
  }

  function submit(e: SubmitEvent) {
    e.preventDefault();
    const secret = secretFromInput(code);
    if (secret) void connect(secret);
    else {
      failure = null;
      incomplete = true;
    }
  }

  // A link pasted into this very tab only changes the fragment.
  function onhashchange() {
    const secret = takeSecret(location, history);
    if (secret) void connect(secret, true);
  }

  const secret = fromLink;
  fromLink = null;
  if (secret && Date.now() - loadedAt < PAIRING_SECONDS * 1000) void connect(secret, true);
</script>

<svelte:window {onhashchange} />

<main>
  <Page title={t("title")}>
    {#snippet leading()}<Logo size={28} />{/snippet}
    {#if linking}
      <div class="linking" role="status">
        <Spinner size={32} />
        <p>{t("connecting")}</p>
      </div>
    {:else}
      {#if failure}
        <div class="failure" role="alert">
          <p>{t(failure)}</p>
          {#if retry}
            <Button small onclick={() => retry && connect(retry, true)}>{t("retry")}</Button>
          {/if}
        </div>
      {/if}

      <form class="stack" onsubmit={submit} novalidate>
        <p class="muted">{t("help")}</p>
        <Input
          label={t("code")}
          value={code}
          oninput={(e) => {
            const input = e.currentTarget as HTMLInputElement;
            // Leave the text alone while it is being corrected in the middle.
            code = input.selectionStart === input.value.length ? formatCode(input.value) : input.value;
            incomplete = false;
          }}
          error={incomplete ? t("incomplete") : undefined}
          placeholder="XXXX-XXXX"
          mono
          autocomplete="off"
          autocapitalize="characters"
          autocorrect="off"
          spellcheck="false"
        />
        <Button type="submit" variant="primary" block {busy}>{t("connect")}</Button>
      </form>

      <Card>
        <h2>{t("where_title")}</h2>
        <ul>
          <li>{t("where_device")}</li>
          <li>{t("where_computer")} <code class="mono">veloce pair</code></li>
        </ul>
      </Card>

      <InstallHint />
    {/if}
  </Page>
</main>

<style>
  main {
    display: flex;
    flex-direction: column;
    height: 100dvh;
    background: var(--v-bg-glow);
  }
  .linking {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--v-space-4);
    padding: var(--v-space-6) 0;
    text-align: center;
  }
  .failure {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--v-space-3);
    padding: var(--v-space-3) var(--v-space-4);
    border: 1px solid var(--v-danger);
    border-radius: var(--v-radius-sm);
    background: var(--v-danger-soft);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-2);
    margin: var(--v-space-2) 0 0;
    padding-left: var(--v-space-5);
  }
  code {
    white-space: nowrap;
  }
</style>
