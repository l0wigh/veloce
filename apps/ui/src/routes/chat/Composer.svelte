<script lang="ts">
  import { untrack } from "svelte";
  import type { Effort } from "../../lib/proto/Effort";
  import { MAX_FILES } from "../../lib/files/upload";
  import { bots, chats, drafts as draftFiles, session } from "../../lib/stores";
  import { Icon, showError, Spinner, toasts, Button, type ModelChoice } from "../../lib/ui";
  import AddMenu from "./AddMenu.svelte";
  import AttachmentList from "./AttachmentList.svelte";
  import { pasted } from "./files";
  import { floating } from "./floating.svelte";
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
  // One floating card at a time: the calls card takes the place of this one.
  $effect(() => {
    const open = floating.open;
    untrack(() => {
      if (open !== "prompt") menu = null;
    });
  });
  $effect(() => {
    const shown = menu !== null;
    untrack(() => {
      if (shown) floating.open = "prompt";
      else if (floating.open === "prompt") floating.open = null;
    });
  });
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
    <div class="files"><AttachmentList {id} {files} {sending} /></div>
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
  <div class="foot">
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
    <div class="left">
      <Button
        icon
        aria-label={t("add")}
        title={t("add")}
        data-popup-key
        aria-haspopup="dialog"
        aria-expanded={menu === "add"}
        onclick={() => (menu = menu === "add" ? null : "add")}
      >
        <Icon name="plus" size={14} />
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
    </div>
    <div class="right">
      <Button
        icon
        variant="ghost"
        aria-label={expanded ? t("collapse") : t("expand")}
        title={expanded ? t("collapse") : t("expand")}
        aria-pressed={expanded}
        onclick={() => (expanded = !expanded)}
      >
        <Icon name={expanded ? "collapse" : "expand"} size={14} />
      </Button>
      <button
        class="action"
        class:stoppable
        type={stoppable ? "button" : "submit"}
        aria-label={stoppable ? t("stop") : t("send")}
        title={stoppable ? t("stop") : t("send")}
        aria-busy={busy}
        disabled={busy || (stoppable ? !connected : !ready)}
        onclick={stoppable ? stop : undefined}
      >
        {#if busy}
          <Spinner size={14} />
        {:else if stoppable}
          <Icon name="stop" size={12} />
        {:else}
          <Icon name="arrow-up" size={14} />
        {/if}
      </button>
    </div>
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
  /* The island of the mock-up: radius 16, a strong filet, the floating shadow. The
     focus is one filet of the accent, at half strength, all around: no line, no
     glow at the bottom. */
  form {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--line-strong);
    border-radius: var(--radius-lg);
    background: var(--card);
    box-shadow: var(--float-shadow);
    transition: border-color var(--dur-fast) ease;
  }
  /* A floating list that holds the focus is not the field: the filet stays. */
  form:focus-within:not(:has(:global(.popup):focus-within)) {
    border-color: var(--accent-focus);
  }
  .files {
    padding: var(--space-2) var(--space-3) 0;
  }
  textarea {
    width: 100%;
    min-height: var(--prompt-min);
    max-height: var(--prompt-max);
    padding: 11px var(--space-3) 6px 14px;
    border: 0;
    border-radius: var(--radius-lg) var(--radius-lg) 0 0;
    outline: none;
    background: none;
    color: var(--text-1);
    resize: none;
    font-size: var(--text-md);
    line-height: 1.45;
  }
  textarea::placeholder {
    color: var(--text-3);
  }
  /* Below 16px, iOS zooms into the field. */
  @media (pointer: coarse), (max-width: 799px) {
    textarea {
      font-size: var(--text-field);
    }
  }
  .expanded textarea {
    min-height: var(--expanded-height);
    max-height: var(--popup-max-height);
  }
  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    padding: 6px 10px 10px;
    min-width: 0;
  }
  .left,
  .right {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .left {
    flex: 1;
  }
  .right {
    flex-shrink: 0;
    gap: var(--space-2);
  }
  /* The send key: a PBT key of the accent, 42×34. Nothing at hover; it sinks when pressed. */
  .action {
    position: relative;
    display: grid;
    place-items: center;
    flex-shrink: 0;
    width: var(--key-send-width);
    height: var(--key-icon);
    padding: 0;
    border: 1px solid var(--key-primary-border);
    border-radius: var(--radius-send);
    background: var(--key-primary-bg);
    box-shadow: inset 0 1px 0 var(--key-primary-glint), 0 var(--lip) 0 var(--accent-deep);
    color: var(--on-accent);
    cursor: pointer;
    transform: translateY(0);
    transition:
      transform var(--dur-press) ease-out,
      box-shadow var(--dur-press) ease-out;
  }
  /* Invisible: the tap area reaches 40px without making the key bigger. */
  .action::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 0;
    right: 0;
    height: var(--touch-target);
    transform: translateY(-50%);
  }
  .action:active:not(:disabled) {
    transform: translateY(var(--press-depth));
    box-shadow: inset 0 1px 0 var(--key-primary-glint), 0 0.5px 0 var(--accent-deep);
  }
  /* "Stop": a plain key. */
  .action.stoppable {
    border-color: var(--key-border);
    background: var(--key-bg);
    box-shadow: var(--key-shadow);
    color: var(--key-text);
  }
  .action.stoppable:active:not(:disabled) {
    box-shadow: var(--key-shadow-pressed);
  }
  .action:disabled {
    opacity: 0.5;
    cursor: default;
  }
</style>
