<script module lang="ts">
  // What was typed survives a visit to another screen.
  const drafts = new Map<number, string>();
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import type { Effort } from "../../lib/proto/Effort";
  import { chats, conversations, session } from "../../lib/stores";
  import { Button, EffortSelect, Icon, showError } from "../../lib/ui";
  import { sends } from "./keys";
  import { t } from "./messages";

  let {
    id,
    bot,
    running,
    reasoning,
    onsent,
  }: {
    id: number;
    bot: string;
    running: boolean;
    reasoning?: Effort;
    onsent: () => void;
  } = $props();

  let text = $state(untrack(() => drafts.get(id) ?? ""));
  let sending = $state(false);
  let stopping = $state(false);
  const connected = $derived(session.status === "open");
  const ready = $derived(connected && !running && !sending && text.trim() !== "");
  const touch = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

  $effect(() => {
    drafts.set(id, text);
  });
  $effect(() => {
    if (!running) stopping = false;
  });

  /** As tall as its text, up to the CSS limit. */
  const grow = (area: HTMLTextAreaElement) => {
    void text;
    area.style.height = "auto";
    area.style.height = `${area.scrollHeight + 2}px`;
  };

  async function send() {
    if (!ready) return;
    sending = true;
    try {
      await chats.send(id, text.trim());
      text = "";
      drafts.delete(id);
      onsent();
    } catch (e) {
      showError(e);
    } finally {
      sending = false;
    }
  }

  function stop() {
    stopping = true;
    chats.cancel(id).catch((e) => {
      stopping = false;
      showError(e);
    });
  }
</script>

<form
  onsubmit={(e) => {
    e.preventDefault();
    void send();
  }}
>
  <textarea
    bind:value={text}
    {@attach grow}
    rows="1"
    readonly={sending}
    aria-label={t("reply", { bot })}
    placeholder={t("reply_hint")}
    enterkeyhint={touch ? "enter" : "send"}
    onkeydown={(e) => {
      if (!sends(e, touch)) return;
      e.preventDefault();
      void send();
    }}></textarea>
  <div class="bar">
    {#if session.can("conversation.set_reasoning")}
      <div class="effort">
        <EffortSelect
          value={reasoning}
          disabled={!connected}
          onchange={(v) => conversations.setReasoning(id, v ?? null).catch(showError)}
        />
      </div>
    {/if}
    <div class="action">
    {#if running && session.can("turn.cancel")}
      <Button variant="danger" busy={stopping} disabled={!connected} onclick={stop}>
        <Icon name="stop" />{t("stop")}
      </Button>
    {:else}
      <Button type="submit" variant="primary" busy={sending} disabled={!ready}>
        <Icon name="send" />{t("send")}
      </Button>
    {/if}
    </div>
  </div>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-2);
    padding: var(--v-space-2) var(--v-space-3);
    border: 1px solid var(--v-border-strong);
    border-radius: var(--v-radius-md);
    background: var(--v-surface);
  }
  textarea {
    width: 100%;
    max-height: 35dvh;
    padding: var(--v-space-2) 0;
    border: 0;
    background: none;
    resize: none;
    /* Below 16px, iOS zooms into the field. */
    font-size: 16px;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
  }
  .action {
    margin-left: auto;
  }
  /* The thinking level gives way, so that Send stays on its line. */
  .effort {
    min-width: 0;
  }
  .effort :global(label) {
    flex-direction: row;
    align-items: center;
    gap: var(--v-space-2);
  }
  .effort :global(select) {
    min-width: 0;
  }
  /* On a phone the word goes above, so that the levels stay readable. */
  @media (max-width: 799px) {
    .bar {
      align-items: flex-end;
    }
    .effort :global(label) {
      flex-direction: column;
      align-items: flex-start;
      gap: 0;
    }
  }
</style>
