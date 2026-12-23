<script lang="ts">
  import { disable, enable, subscription, support, type Support } from "../../lib/push";
  import { client, prefs, session } from "../../lib/stores";
  import {
    Button, Card, errorText, Notice, Section, showError, Spinner,
  } from "../../lib/ui";
  import { t } from "./messages";

  let can = $state<Support>("ok");
  let status = $state.raw<{ available: boolean; key: string | null; subscribed: boolean } | null>(
    null,
  );
  let failed = $state("");
  let busy = $state(false);

  async function load(lang: string) {
    failed = "";
    can = support();
    if (can !== "ok") return;
    try {
      const endpoint = (await subscription())?.endpoint;
      status = await client.call("push.status", { endpoint, lang });
    } catch (e) {
      failed = errorText(e);
    }
  }
  $effect(() => {
    if (session.can("push.status")) void load(prefs.locale);
  });

  async function toggle() {
    if (!status?.key) return;
    busy = true;
    try {
      if (status.subscribed) await disable(client);
      else await enable(client, status.key, prefs.locale);
    } catch (e) {
      showError(e);
    } finally {
      busy = false;
      await load(prefs.locale);
    }
  }
</script>

{#if session.can("push.status")}
  <Section title={t("push")}>
    <Card>
      <div class="stack">
        <p>{t("push_help")}</p>
        {#if can !== "ok"}
          <p role="status">{t(`push_${can}`)}</p>
        {:else if failed}
          <Notice tone="danger" role="alert">
            {failed}
            {#snippet action()}<Button small onclick={() => load(prefs.locale)}>{t("retry")}</Button>{/snippet}
          </Notice>
        {:else if !status}
          <Spinner />
        {:else if !status.available}
          <p role="status">{t("push_unpaired")}</p>
        {:else}
          <p role="status">{status.subscribed ? t("push_on") : t("push_off")}</p>
          <div>
            <Button variant={status.subscribed ? undefined : "primary"} {busy} onclick={toggle}>
              {status.subscribed ? t("push_disable") : t("push_enable")}
            </Button>
          </div>
        {/if}
      </div>
    </Card>
  </Section>
{:else if session.info}
  <Section title={t("push")}>
    <p class="muted">{t("unsupported")}</p>
  </Section>
{/if}

<style>
</style>
