<script lang="ts">
  import { untrack } from "svelte";
  import type { Conversation } from "../../lib/proto/Conversation";
  import { conversations } from "../../lib/stores";
  import { Button, Input, Modal, showError } from "../../lib/ui";
  import { t as common } from "../../lib/ui/messages";
  import { t } from "./messages";

  let { conversation, onclose }: { conversation: Conversation; onclose: () => void } = $props();

  let title = $state(untrack(() => conversation.title));
  let busy = $state(false);

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (!title.trim() || busy) return;
    busy = true;
    try {
      await conversations.rename(conversation.id, title.trim());
      onclose();
    } catch (e) {
      showError(e);
    } finally {
      busy = false;
    }
  }
</script>

<Modal title={t("rename_title")} {onclose}>
  <form class="stack" onsubmit={save}>
    <Input label={t("name")} bind:value={title} maxlength={120} />
    <div class="end">
      <Button onclick={onclose}>{common("cancel")}</Button>
      <Button type="submit" variant="primary" {busy} disabled={!title.trim()}>{t("save")}</Button>
    </div>
  </form>
</Modal>

<style>
  .end {
    display: flex;
    justify-content: flex-end;
    gap: var(--v-space-2);
  }
</style>
