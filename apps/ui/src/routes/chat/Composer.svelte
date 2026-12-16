<script module lang="ts">
  // What was typed survives a visit to another screen.
  const drafts = new Map<number, string>();
</script>

<script lang="ts">
  import { untrack } from "svelte";
  import type { Effort } from "../../lib/proto/Effort";
  import { attachmentUrl, MAX_FILES } from "../../lib/files/upload";
  import { bots, chats, conversations, drafts as draftFiles, session } from "../../lib/stores";
  import {
    EffortSelect,
    Icon,
    ModelSelect,
    showError,
    Spinner,
    toasts,
    type ModelChoice,
  } from "../../lib/ui";
  import { fileSize } from "./format";
  import { pasted } from "./files";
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
  const files = $derived(draftFiles.of(id));
  // Sending waits for the uploads; a failed one is removed by hand, never dropped unsaid.
  const ready = $derived(
    connected && !sending && (text.trim() !== "" || files.length > 0) && files.every((f) => f.id),
  );
  // One button for both: it sends what is typed, else stops the reply under way.
  const stoppable = $derived(
    running && text.trim() === "" && files.length === 0 && session.can("turn.cancel"),
  );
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
    // More may be attached while this one leaves.
    const sent = [...files];
    try {
      const ids = sent.length ? sent.map((f) => f.id!) : undefined;
      await chats.send(id, text.trim(), undefined, ids);
      text = "";
      drafts.delete(id);
      draftFiles.remove(
        id,
        sent.map((f) => f.key),
      );
      onsent();
    } catch (e) {
      showError(e);
    } finally {
      sending = false;
    }
  }

  let picker: HTMLInputElement;

  export function add(list: Iterable<File>) {
    if (!draftFiles.add(id, list)) toasts.show(t("too_many_files", { n: MAX_FILES }), "danger");
  }

  function paste(e: ClipboardEvent) {
    // A dialog over the chat has its own fields.
    if ((e.target as Element).closest?.("dialog")) return;
    const found = pasted(e.clipboardData);
    if (!found.length) return;
    e.preventDefault();
    add(found);
  }

  function stop() {
    stopping = true;
    chats.cancel(id).catch((e) => {
      stopping = false;
      showError(e);
    });
  }
</script>

<svelte:window onpaste={paste} />

<form
  onsubmit={(e) => {
    e.preventDefault();
    void send();
  }}
>
  {#if files.length}
    <ul class="files" aria-label={t("attached")}>
      {#each files as file (file.key)}
        <li class:failed={file.error}>
          {#if file.image && file.id}
            <img src={attachmentUrl(file.id)} alt="" />
          {:else if !file.id && !file.error}
            <Spinner size={16} />
          {:else}
            <Icon name="file" />
          {/if}
          <span class="meta">
            <span class="name">{file.name}</span>
            {#if file.error}
              <small role="alert">{t(`upload_${file.error}`)}</small>
            {:else if file.id}
              <small>{fileSize(file.size)}</small>
            {:else}
              <progress
                max="1"
                value={file.progress}
                aria-label={t("uploading", {
                  name: file.name,
                  percent: Math.round(file.progress * 100),
                })}
              ></progress>
            {/if}
          </span>
          <button
            type="button"
            class="remove"
            aria-label={t("remove_file", { name: file.name })}
            title={t("remove_file", { name: file.name })}
            disabled={sending}
            onclick={() => draftFiles.remove(id, [file.key])}
          >
            <Icon name="close" size={14} />
          </button>
        </li>
      {/each}
    </ul>
  {/if}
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
      <ModelSelect
        value={model}
        inherited={botModel}
        disabled={!connected || running}
        onchange={(v) => conversations.setModel(id, v).catch(showError)}
      />
    {/if}
    {#if session.can("conversation.set_reasoning")}
      <EffortSelect
        value={reasoning}
        inherited={botReasoning}
        disabled={!connected}
        onchange={(v) => conversations.setReasoning(id, v ?? null).catch(showError)}
      />
    {/if}
    <input
      bind:this={picker}
      type="file"
      multiple
      hidden
      onchange={(e) => {
        add(e.currentTarget.files ?? []);
        // The same file may be chosen again.
        e.currentTarget.value = "";
      }}
    />
    <button
      type="button"
      class="attach"
      aria-label={t("attach")}
      title={t("attach")}
      onclick={() => picker.click()}
    >
      <Icon name="paperclip" />
    </button>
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
  /* The model's name gives way, so that the level stays whole and Send on its line. */
  .bar :global(.picker) {
    flex: 0 0 auto;
  }
  .bar :global(.picker:first-child) {
    flex-shrink: 1;
  }
  /* The word stays for screen readers: the icon stands for it. */
  .bar :global(.caption) {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .action {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: 36px;
    height: 36px;
    padding: 0;
    border: 0;
    border-radius: var(--v-radius-control);
    background: var(--v-accent);
    color: var(--v-accent-ink);
    cursor: pointer;
  }
  .attach,
  .remove {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    padding: 0;
    border: 0;
    border-radius: var(--v-radius-control);
    background: none;
    color: var(--v-muted);
    cursor: pointer;
  }
  .attach {
    width: 36px;
    height: 36px;
    margin-left: auto;
  }
  .remove {
    width: 28px;
    height: 28px;
  }
  .files {
    display: flex;
    flex-wrap: wrap;
    gap: var(--v-space-2);
    max-height: 132px;
    overflow-y: auto;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .files li {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
    max-width: 100%;
    padding: var(--v-space-1);
    padding-left: var(--v-space-2);
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-sm);
    background: var(--v-surface-2);
    font-size: var(--v-text-sm);
  }
  .files img {
    width: 40px;
    height: 40px;
    border-radius: var(--v-radius-sm);
    object-fit: cover;
  }
  .files .failed {
    background: var(--v-danger-soft);
    color: var(--v-danger);
  }
  .meta {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  progress {
    width: 100%;
    height: 4px;
    accent-color: var(--v-accent);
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
    .action,
    .attach {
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
