<script lang="ts">
  import type { Effort } from "../../lib/proto/Effort";
  import { MAX_FILES } from "../../lib/files/upload";
  import { bots, chats, drafts as draftFiles, session } from "../../lib/stores";
  import { Icon, showError, Spinner, toasts, Button, type ModelChoice } from "../../lib/ui";
  import AddMenu from "./AddMenu.svelte";
  import AttachmentList from "./AttachmentList.svelte";
  import { pasted } from "./files";
  import { sends } from "./keys";
  import { t } from "./messages";
  import PromptCapsule from "./PromptCapsule.svelte";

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

  // Kept in the store: it survives a visit to another screen.
  const text = $derived(draftFiles.text(id));
  let sending = $state(false);
  let stopping = $state(false);
  /** The floating card that is open above the prompt. */
  let menu = $state<string | null>(null);
  let expanded = $state(false);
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
      draftFiles.setText(id, "");
      draftFiles.remove(
        id,
        sent.map((f) => f.key),
      );
      menu = null;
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
  class:expanded
  onsubmit={(e) => {
    e.preventDefault();
    void send();
  }}
>
  {#if files.length}
    <AttachmentList {id} {files} {sending} />
  {/if}
  <textarea
    bind:value={() => text, (v) => draftFiles.setText(id, v)}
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
    <Button
      square
      aria-label={t("add")}
      title={t("add")}
      data-popup-key
      aria-haspopup="dialog"
      aria-expanded={menu === "add"}
      onclick={() => (menu = menu === "add" ? null : "add")}
    >
      <Icon name="plus" />
    </Button>
    <PromptCapsule
      {id}
      {model}
      {botModel}
      {reasoning}
      {botReasoning}
      {connected}
      {running}
      {menu}
      onmenu={(m) => (menu = m)}
    />
    <span class="gap"></span>
    <Button
      square
      variant="ghost"
      aria-label={expanded ? t("collapse") : t("expand")}
      title={expanded ? t("collapse") : t("expand")}
      aria-pressed={expanded}
      onclick={() => (expanded = !expanded)}
    >
      <Icon name={expanded ? "collapse" : "expand"} />
    </Button>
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
  {#if menu === "add"}
    <AddMenu
      onclose={() => (menu = null)}
      onattach={() => {
        menu = null;
        picker.click();
      }}
    />
  {/if}
</form>

<style>
  /* An island, away from the edges: the focus is shown by its border. */
  form {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--surface-2);
    box-shadow: var(--float-shadow);
  }
  form:focus-within {
    border-color: var(--accent);
  }
  textarea {
    width: 100%;
    min-height: var(--prompt-min);
    max-height: var(--prompt-max);
    padding: 0;
    border: 0;
    outline: none;
    background: none;
    color: var(--text-1);
    resize: none;
    /* Below 16px, iOS zooms into the field. */
    font-size: var(--text-field);
  }
  .expanded textarea {
    min-height: var(--expanded-height);
    max-height: var(--popup-max-height);
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
  }
  .gap {
    flex: 1;
  }
  .action {
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: var(--key-square);
    height: var(--key-square);
    padding: 0;
    border: 1px solid var(--key-primary-border);
    border-radius: var(--radius-pill);
    background: var(--key-primary-bg);
    box-shadow: var(--key-primary-shadow);
    color: var(--on-accent);
    cursor: pointer;
    transition:
      background-color var(--dur-fast) ease,
      transform var(--dur-press) ease-out,
      box-shadow var(--dur-press) ease-out;
  }
  .action:hover:not(:disabled) {
    background: var(--key-primary-bg-hover);
  }
  .action:active:not(:disabled) {
    transform: translateY(var(--press-depth));
    box-shadow: var(--key-primary-shadow-pressed);
  }
  .action:disabled {
    opacity: 0.5;
    cursor: default;
  }
  .glyph {
    display: flex;
    grid-area: 1 / 1;
    transition:
      opacity var(--dur-panel),
      transform var(--dur-panel);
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
</style>
