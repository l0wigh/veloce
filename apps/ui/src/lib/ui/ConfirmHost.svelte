<script lang="ts">
  import Button from "./Button.svelte";
  import { confirms } from "./confirm.svelte";
  import { t } from "./messages";
  import Modal from "./Modal.svelte";
</script>

{#if confirms.current}
  {@const request = confirms.current}
  <Modal title={request.title} onclose={() => request.done(false)}>
    <p>{request.message}</p>
    {#snippet actions()}
      <Button onclick={() => request.done(false)}>{t("cancel")}</Button>
      <Button variant={request.danger ? "danger" : "primary"} onclick={() => request.done(true)}>
        {request.confirmLabel ?? t("confirm")}
      </Button>
    {/snippet}
  </Modal>
{/if}
