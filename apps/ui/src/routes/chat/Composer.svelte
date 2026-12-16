<script module lang="ts">
  // What was typed survives a visit to another screen.
  const drafts = new Map<number, string>();
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import type { Effort } from "../../lib/proto/Effort";
  import { bots, chats, conversations, session } from "../../lib/stores";
  import {
    EffortSelect,
    Icon,
    ModelSelect,
    showError,
    Spinner,
    type ModelChoice,
  } from "../../lib/ui";
  import { sends } from "./keys";
  import { t } from "./messages";

  let {
    id,
    bot,
    running,
    reasoning,
    model,
    onsent,
  }: {
    id: number;
    bot: string;
    running: boolean;
    reasoning?: Effort;
    /** The conversation's own; without it, the bot's. */
    model?: ModelChoice;
    onsent: () => void;
  } = $props();

  let text = $state(untrack(() => drafts.get(id) ?? ""));
  let sending = $state(false);
  let stopping = $state(false);
  const connected = $derived(session.status === "open");
  const ready = $derived(connected && !running && !sending && text.trim() !== "");
  // One button for both: it sends, or stops the reply under way.
  const stoppable = $derived(running && session.can("turn.cancel"));
  const busy = $derived(stoppable ? stopping : sending);
  const touch = typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches;

  // Without a level or model of its own, the conversation follows its bot: show which.
  let botReasoning = $state<Effort | undefined>();
  let botModel = $state<string | undefined>();
  $effect(() => {
    const name = bot;
    botReasoning = undefined;
    botModel = undefined;
    if (!name || !connected || !session.can("bot.get")) return;
    let current = true;
    bots
      .get(name)
      .then((d) => {
        if (current) [botReasoning, botModel] = [d.spec.reasoning, d.spec.model];
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  });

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
    {#if session.can("conversation.set_model")}
      <div class="pill model">
        <Icon name="bot" size={14} />
        <ModelSelect
          value={model}
          inherited={botModel}
          disabled={!connected || running}
          onchange={(v) => conversations.setModel(id, v).catch(showError)}
        />
      </div>
    {/if}
    {#if session.can("conversation.set_reasoning")}
      <div class="pill effort">
        <Icon name="sparkles" size={14} />
        <EffortSelect
          value={reasoning}
          inherited={botReasoning}
          disabled={!connected}
          onchange={(v) => conversations.setReasoning(id, v ?? null).catch(showError)}
        />
      </div>
    {/if}
    <button
      class="action"
      class:stoppable
      class:busy
      type={stoppable ? "button" : "submit"}
      aria-label={stoppable ? t("stop") : t("send")}
      title={stoppable ? t("stop") : t("send")}
      aria-busy={busy}
      disabled={busy || (stoppable ? !connected : !ready)}
      onclick={stoppable ? stop : undefined}
    >
      {#if busy}
        <Spinner size={16} />
      {:else}
        <span class="glyph send"><Icon name="arrow-up" /></span>
        <span class="glyph halt"><Icon name="stop" /></span>
      {/if}
    </button>
  </div>
</form>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-3);
    padding: var(--v-space-4);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-xl);
    background: var(--v-surface);
    box-shadow: var(--v-shadow-soft);
  }
  /* The card shows the focus of its borderless field. */
  form:has(textarea:focus-visible) {
    border-color: var(--v-accent);
  }
  textarea {
    width: 100%;
    min-height: 64px;
    max-height: 120px;
    padding: 0;
    border: 0;
    outline: none;
    background: none;
    resize: none;
    /* Below 16px, iOS zooms into the field. */
    font-size: var(--v-text-lg);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
  }
  /* The pills give way, so that Send stays on its line. */
  .pill {
    display: flex;
    align-items: center;
    gap: var(--v-space-1);
    min-width: 0;
    height: 32px;
    padding-left: var(--v-space-3);
    padding-right: var(--v-space-1);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-pill);
    color: var(--v-muted);
  }
  .pill :global(label) {
    min-width: 0;
  }
  /* The word stays for screen readers: the icon stands for it. */
  .pill :global(span) {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .pill :global(select) {
    width: 100%;
    min-width: 0;
    min-height: 30px;
    padding: 0 var(--v-space-1);
    border: 0;
    border-radius: var(--v-radius-pill);
    background: var(--v-surface);
    font-size: var(--v-text-xs);
    text-overflow: ellipsis;
  }
  .action {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 36px;
    height: 36px;
    margin-left: auto;
    padding: 0;
    border: 0;
    border-radius: var(--v-radius-control);
    background: var(--v-accent);
    color: var(--v-accent-ink);
    cursor: pointer;
  }
  .action:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .glyph {
    display: flex;
    grid-area: 1 / 1;
    transition:
      opacity 200ms,
      transform 200ms;
  }
  .halt :global(svg) {
    fill: currentColor;
  }
  .halt,
  .stoppable .send {
    opacity: 0;
    transform: scale(0.5);
  }
  .stoppable .halt {
    opacity: 1;
    transform: none;
  }
  /* On a phone, the bar shrinks: a smaller select and send button still fit. */
  @media (max-width: 799px) {
    form {
      gap: var(--v-space-2);
      padding: var(--v-space-3);
    }
    .pill {
      gap: var(--v-space-1);
      height: 28px;
      padding-left: var(--v-space-2);
    }
    .pill :global(svg) {
      width: 12px;
      height: 12px;
    }
    /* Below 16px, iOS zooms into a focused select: accepted here. */
    .pill :global(select) {
      min-height: 26px;
      font-size: var(--v-text-xs);
    }
    .action {
      width: 32px;
      height: 32px;
    }
    .action :global(svg) {
      width: 16px;
      height: 16px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .glyph {
      transition: none;
    }
  }
</style>
