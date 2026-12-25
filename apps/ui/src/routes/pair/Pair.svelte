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
  import Notice from "../../lib/ui/Notice.svelte";
  import Logo from "../../lib/ui/Logo.svelte";
  import Input from "../../lib/ui/Input.svelte";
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
  let failure = $state<PairFailure | null>(null);
  let incomplete = $state(false);
  /** The secret of a link that could not be sent: worth another try. */
  let retry = $state<string | null>(null);

  async function connect(secret: string, link = false) {
    busy = true;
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
  <div class="card">
    <div class="brand"><Logo size={26} /><span>veloce</span></div>
    <div class="head">
      <h1>{t("title")}</h1>
      <p class="muted">{t("help")}</p>
    </div>

    <form class="stack" onsubmit={submit} novalidate>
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
        readonly={busy}
        autocomplete="off"
        autocapitalize="characters"
        autocorrect="off"
        spellcheck="false"
      />
      {#if failure}
        <Notice tone="danger" role="alert">
          {t(failure)}
          {#snippet action()}
            {#if retry}
              <Button small onclick={() => retry && connect(retry, true)}>{t("retry")}</Button>
            {/if}
          {/snippet}
        </Notice>
      {/if}
      <Button type="submit" variant="primary" block {busy}>{t(busy ? "connecting" : "connect")}</Button>
      <p class="sr" role="status">{busy ? t("connecting") : ""}</p>
    </form>

    <section>
      <h2>{t("where_title")}</h2>
      <ul>
        <li>{t("where_device")}</li>
        <li>{t("where_computer")} <code class="mono">veloce pair</code></li>
      </ul>
    </section>

    <InstallHint plain />
  </div>
</main>

<style>
  main {
    display: flex;
    height: 100dvh;
    padding: max(var(--space-4), env(safe-area-inset-top)) var(--space-4)
      max(var(--space-4), env(safe-area-inset-bottom));
    overflow-y: auto;
    background: var(--canvas);
  }
  /* Auto margins, not centering: a card taller than the screen keeps its top. */
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    width: 100%;
    max-width: 440px;
    margin: auto;
    padding: 20px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: var(--text-lg);
    font-weight: 600;
    letter-spacing: -0.02em;
  }
  .head {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  h1 {
    font-size: var(--text-lg);
    font-weight: 600;
  }
  .head p,
  section {
    font-size: var(--text-sm);
  }
  /* On a phone the page is the card. */
  @media (max-width: 799px) {
    .card {
      padding: 0;
      border: 0;
    }
  }
  section {
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--surface);
    color: var(--text-2);
  }
  h2 {
    color: var(--text-1);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: var(--space-2) 0 0;
    padding-left: var(--space-4);
  }
  code {
    color: var(--text-1);
    white-space: nowrap;
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
