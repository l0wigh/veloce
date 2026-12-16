<script lang="ts">
  // Stub: the "permissions" track replaces this folder. Mounted by the shell
  // once, above every screen.
  import { chats, ui } from "../../lib/stores";
  import Modal from "../../lib/ui/Modal.svelte";
  import { t } from "./messages";

  $effect(() => {
    if (chats.pending.length === 0) ui.permissionsOpen = false;
  });
</script>

{#if ui.permissionsOpen}
  <Modal title={t("title")} onclose={() => (ui.permissionsOpen = false)}>
    <p class="muted">{t("soon")}</p>
  </Modal>
{/if}
