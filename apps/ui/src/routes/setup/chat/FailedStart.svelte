<script lang="ts">
  // Under the error of a first message that got no reply.
  import { chats, conversations, session } from "../../../lib/stores";
  import { Button, showError } from "../../../lib/ui";
  import { flow } from "../flow.svelte";
  import { net } from "../net.svelte";
  import { once, type Failure } from "./first";
  import { t } from "./messages";

  let {
    id,
    bot,
    model,
    failed,
    onsent,
  }: {
    id: number;
    bot: string;
    /** The model the conversation has of its own, if any. */
    model?: string;
    failed: Failure;
    onsent: () => void;
  } = $props();

  const single = once();
  let sent = $state<string | null>(null);
  let changing = $state(false);
  let here = true;
  $effect(() => () => void (here = false));

  async function retry() {
    const { key, message } = failed;
    if (!message || !net.ok) return;
    try {
      const done = await single(key, () => {
        sent = key;
        return chats.send(id, message.text, undefined, message.attachments);
      });
      if (done) onsent();
    } catch (e) {
      sent = null;
      showError(e);
    }
  }

  async function change() {
    changing = true;
    try {
      // Its own model would win over the new one of the bot.
      if ((model || conversations.get(id)?.model) && session.can("conversation.set_model")) {
        await conversations.setModel(id, undefined);
      }
      if (here) flow.change(bot, id);
    } catch (e) {
      showError(e);
    } finally {
      changing = false;
    }
  }
</script>

{#if failed.silent}<p role="status">{t("no_reply")}</p>{/if}
<div class="actions">
  <Button busy={changing} disabled={!net.ok} onclick={change}>{t("change")}</Button>
  {#if failed.message && session.can("message.send")}
    <Button variant="primary" disabled={!net.ok || sent === failed.key} onclick={retry}>{t("retry")}</Button>
  {/if}
</div>

<style>
  p {
    color: var(--text-2);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .actions :global(.key) {
    min-height: var(--touch);
  }
</style>
