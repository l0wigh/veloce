<script lang="ts">
  import type { Pairing } from "../../lib/proto/Pairing";
  import { client } from "../../lib/stores";
  import Button from "../../lib/ui/Button.svelte";
  import Card from "../../lib/ui/Card.svelte";
  import Input from "../../lib/ui/Input.svelte";
  import Notice from "../../lib/ui/Notice.svelte";
  import QrImage from "../../lib/ui/QrImage.svelte";
  import Spinner from "../../lib/ui/Spinner.svelte";
  import { errorText, toasts } from "../../lib/ui/toast.svelte";
  import { countdown, deadline, isLocalLink } from "./logic";
  import { t } from "./messages";

  let { onclose }: { onclose: () => void } = $props();

  let pairing = $state.raw<Pairing | null>(null);
  let until = $state(0);
  let now = $state(Date.now());
  let used = $state(false);
  let error = $state("");
  let link = $state<HTMLInputElement | HTMLTextAreaElement>();

  const left = $derived(until - now);

  async function create() {
    pairing = null;
    used = false;
    error = "";
    try {
      const made = await client.call("pairing.create");
      now = Date.now();
      until = deadline(made.expires_at, now);
      pairing = made;
    } catch (e) {
      error = errorText(e);
    }
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(pairing!.url);
      toasts.show(t("copied"), "ok");
    } catch {
      // No clipboard without HTTPS: select the link instead.
      link?.focus();
      link?.select();
      toasts.show(t("copy_by_hand"));
    }
  }

  void create();

  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(timer);
  });

  // A code works once: a new device has used it. And removing a device cancels
  // the codes that wait: it may have made one.
  $effect(() =>
    client.onNotification((n) => {
      if (n.method === "device_paired") used = true;
      else if (n.method === "device_revoked") until = 0;
    }),
  );
</script>

<Card>
  <div class="add">
    <h2>{t("add")}</h2>
    {#if error}
      <Notice tone="danger" role="alert">
        {error}
        {#snippet action()}<Button small onclick={create}>{t("retry")}</Button>{/snippet}
      </Notice>
    {:else if !pairing}
      <Spinner size={28} label={t("preparing")} />
    {:else if used}
      <p>{t("used")}</p>
      <Button onclick={create}>{t("another")}</Button>
    {:else if left <= 0}
      <p role="status">{t("expired")}</p>
      <Button variant="primary" onclick={create}>{t("new_code")}</Button>
    {:else}
      {#if isLocalLink(pairing.url)}
        <Notice>{t("local_only")} <code class="mono">veloce web caddy</code></Notice>
      {/if}
      <p>{t("scan")}</p>
      <QrImage svg={pairing.qr_svg} label={t("qr")} />
      <p class="muted">{t("or_code")}</p>
      <p class="code mono">{pairing.code}</p>
      <Input label={t("link")} bind:element={link} value={pairing.url} readonly mono />
      <Button onclick={copy}>{t("copy")}</Button>
      <p class="muted">{t("valid", { time: countdown(left) })}</p>
    {/if}
    <Button onclick={onclose}>{t("close")}</Button>
  </div>
</Card>

<style>
  .add {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--space-3);
    text-align: center;
  }
  .code {
    font-size: var(--text-xl);
    font-weight: 700;
    letter-spacing: var(--tracking-code);
    user-select: all;
  }
</style>
