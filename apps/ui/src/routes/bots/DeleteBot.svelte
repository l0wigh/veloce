<script lang="ts">
  import { bots, conversations } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, Checkbox, Modal, showError, toasts,
  } from "../../lib/ui";
  import { t } from "./messages";

  let { name, onclose }: { name: string; onclose: () => void } = $props();

  let data = $state(false);
  let busy = $state(false);

  async function remove() {
    busy = true;
    try {
      await bots.remove(name, data);
      toasts.show(t("deleted", { name }), "ok");
      onclose();
      void conversations.refresh().catch(() => {});
    } catch (error) {
      showError(error);
      busy = false;
    }
  }
</script>

<Modal title={t("delete_title", { name })} {onclose}>
  <div class="stack">
    <div class="warning">
      <BotFrame size="lg" bot={name}><Avatar bot={name} state="error" size={28} /></BotFrame>
      <p>{t("delete_warning")}</p>
    </div>
    <Checkbox bind:checked={data} label={t("delete_data")} hint={t("delete_data_hint")} />
  </div>
  {#snippet actions()}
    <Button onclick={onclose}>{t("cancel")}</Button>
    <Button variant="danger" {busy} onclick={remove}>{t("delete")}</Button>
  {/snippet}
</Modal>

<style>
  .warning {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
</style>
