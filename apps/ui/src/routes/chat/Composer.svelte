<script lang="ts">
  import { tick, untrack } from "svelte";
  import type { Effort } from "../../lib/proto/Effort";
  import type { SkillInfo } from "../../lib/proto/SkillInfo";
  import { MAX_FILES } from "../../lib/files/upload";
  import {
    bots,
    chats,
    client,
    conversations,
    drafts as draftFiles,
    pendingRequests,
    session,
    ui,
    voice,
  } from "../../lib/stores";
  import type { VoicePackage } from "../../lib/proto/VoicePackage";
  import type { VoiceSide } from "../../lib/proto/VoiceSide";
  import { router } from "../../lib/router/router.svelte";
  import { keyOf } from "../permissions/queue";
  import { t as permissionWords } from "../permissions/messages";
  import { Icon, showError, Spinner, toasts, type ModelChoice } from "../../lib/ui";
  import AddMenu from "./AddMenu.svelte";
  import AttachmentList from "./AttachmentList.svelte";
  import GoalWindow from "./GoalWindow.svelte";
  import { goalCommand } from "./goals";
  import { pasted } from "./files";
  import { floating } from "./floating.svelte";
  import { sends } from "./keys";
  import MentionList from "./MentionList.svelte";
  import {
    botEntries,
    commandEntries,
    goalEntries,
    fileEntries,
    modeCommand,
    MODES,
    insert,
    Latest,
    listKey,
    skillEntries,
    trigger,
    type Entry,
    type Mode,
  } from "./mentions";
  import { t } from "./messages";
  import PromptCapsule from "./PromptCapsule.svelte";
  import VoiceApproval from "./VoiceApproval.svelte";
  import VoiceDock from "./VoiceDock.svelte";
  import { t as voiceWords } from "./voiceMessages";
  import VoicePrompt from "./VoicePrompt.svelte";

  let {
    id,
    bot,
    running,
    reasoning,
    model,
    plan = false,
    copilot = false,
    goal,
    onsent,
  }: {
    id: number;
    bot: string;
    running: boolean;
    reasoning?: Effort;
    /** Plan mode is on for this conversation. */
    plan?: boolean;
    /** Copilot mode is on for this conversation. */
    copilot?: boolean;
    /** A goal is under way (running or paused): another cannot start. */
    goal?: boolean;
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
  const canPlan = $derived(session.can("conversation.set_plan"));
  const canCopilot = $derived(session.can("conversation.set_copilot"));
  /** The modes this server can switch. */
  const modes = $derived(MODES.filter((m) => (m === "plan" ? canPlan : canCopilot)));
  const modeOn = (mode: Mode) => (mode === "plan" ? plan : copilot);
  const setMode = (mode: Mode, on: boolean) =>
    mode === "plan" ? conversations.setPlan(id, on) : conversations.setCopilot(id, on);
  const canGoal = $derived(session.can("goal.start"));
  /** The start window is open, with what was typed after `/goal`. */
  let goalWindow = $state<string | null>(null);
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

  // `@` and `/`: a list that inserts text. The card is "mention" of the prompt's.
  let area: HTMLTextAreaElement;
  let caret = $state(0);
  /** The sign whose list was closed by Escape stays closed until another one. */
  let dismissed = $state<number | null>(null);
  let found = $state<Entry[]>([]);
  let skills = $state<SkillInfo[]>([]);
  let active = $state(0);
  const at = $derived(menu === "mention" ? trigger(text, caret) : null);
  const entries = $derived.by((): Entry[] => {
    if (!at) return [];
    if (at.kind === "slash") {
      return [
        ...commandEntries(
          at.query,
          modes.map((name) => ({ name, detail: t(`${name}_command`) })),
        ),
        ...(canGoal ? goalEntries(at.query, t("goal_command")) : []),
        ...(session.can("skill.list")
          ? skillEntries(
              skills.filter((s) => !modes.some((m) => m === s.name) && (!canGoal || s.name !== "goal")),
              at.query,
            )
          : []),
      ];
    }
    // A server without a method has no such section, and no error.
    return [
      ...(session.can("bot.list") ? botEntries(bots.names, bot, at.query) : []),
      ...(session.can("fs.complete") ? found : []),
    ];
  });
  const open = $derived(entries.length > 0);
  const current = $derived(Math.min(active, entries.length - 1));
  const listId = $derived(`mention-${id}`);

  const completer = new Latest(
    (query: string) => client.call("fs.complete", { conversation: id, query }),
    (answer) => (found = fileEntries(answer)),
  );
  // Plain values, so that a keystroke that changes neither asks nothing.
  const fileQuery = $derived(at?.kind === "at" ? at.query : null);
  const slashing = $derived(at?.kind === "slash");
  $effect(() => {
    const query = fileQuery;
    const asks = query !== null && connected && session.can("fs.complete");
    untrack(() => {
      if (asks) completer.ask(query);
      else {
        completer.cancel();
        found = [];
      }
    });
  });
  $effect(() => () => completer.cancel());
  // The skills are asked each time the list opens: they may have changed.
  $effect(() => {
    const asks = slashing && connected && session.can("skill.list");
    const name = bot;
    if (!asks) return;
    let live = true;
    client
      .call("skill.list", { bot: name, conversation: id })
      .then((list) => {
        if (live) skills = list;
      })
      .catch(() => {});
    return () => {
      live = false;
    };
  });

  /** After every key or tap that may have moved the caret or the text. */
  function track() {
    const here = trigger(area.value, area.selectionStart);
    if (!here) dismissed = null;
    if (here && here.start !== dismissed) {
      if (menu !== "mention") active = 0;
      menu = "mention";
      caret = area.selectionStart;
    } else if (menu === "mention") {
      menu = null;
    }
  }

  async function pick(entry: Entry) {
    if (!at) return;
    const done = insert(area.value, area.selectionStart, at, entry);
    draftFiles.setText(id, done.text);
    active = 0;
    await tick();
    area.focus();
    area.setSelectionRange(done.caret, done.caret);
    track();
  }

  /** The keys of the open list; true if one was used. */
  function onlist(e: KeyboardEvent): boolean {
    const move = open ? listKey(e, entries.length, current) : null;
    if (!move) return false;
    if (move === "pick") void pick(entries[current]);
    else if (move === "close") {
      dismissed = at!.start;
      menu = null;
    } else active = move.to;
    e.preventDefault();
    return true;
  }

  async function send() {
    if (!ready) return;
    sending = true;
    // More may be attached while this one leaves.
    const sent = [...files];
    try {
      let body = text.trim();
      // `/goal`: never sent; the start window opens with the objective.
      const goalAsked = canGoal ? goalCommand(body) : null;
      if (goalAsked) {
        menu = null;
        goalWindow = goalAsked.rest;
        return;
      }
      // `/plan`, `/copilot`: the mode first, then what follows it, if anything.
      const command = modeCommand(body, modes);
      if (command) {
        // Alone, the command switches; with a text, it turns the mode on.
        const alone = command.rest === "" && sent.length === 0;
        await setMode(command.mode, alone ? !modeOn(command.mode) : true);
        body = command.rest;
      }
      if (body === "" && sent.length === 0) {
        // Only the command: nothing is sent.
        draftFiles.setText(id, "");
        menu = null;
        return;
      }
      const ids = sent.length ? sent.map((f) => f.id!) : undefined;
      await chats.send(id, body, undefined, ids);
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

  // The call of this conversation takes the place of the field, which stays.
  const call = $derived(voice.call?.conversation === id ? voice.call : null);
  const canVoice = $derived(session.can("voice.status"));
  /** The field is shown under the call. */
  let keyboard = $state(false);
  // Read ahead: the click that begins a call must not wait.
  $effect(() => {
    if (connected && canVoice) untrack(() => voice.status || void voice.load());
  });
  let calling = false;
  $effect(() => {
    const on = call !== null;
    untrack(() => {
      if (on === calling) return;
      calling = on;
      keyboard = false;
      menu = null;
      // On a phone, the focus would raise the keyboard.
      if (!on && !touch) void tick().then(() => area?.focus());
    });
  });
  // The microphone never stays open once its commands are gone.
  $effect(() => {
    const here = id;
    return () => {
      if (voice.call?.conversation === here) voice.end();
    };
  });

  function engineName(side: VoiceSide | undefined, local: VoicePackage): string {
    if (!side) return "";
    if (side.engine === "browser") return voiceWords("browser");
    if (side.engine === "local") {
      return voice.status?.packages.find((p) => p.package === local)?.name ?? "";
    }
    if (side.model) return side.model;
    try {
      return new URL(side.url ?? "").host;
    } catch {
      return side.url ?? "";
    }
  }

  const problem = $derived(
    call ? call.problem : voice.refused?.conversation === id ? voice.refused.problem : null,
  );

  const request = $derived(call ? pendingRequests().find((p) => p.conversation === id) : undefined);
  const requestKey = $derived(request && keyOf(request));
  // A request that has just appeared is inert: a click aimed at what was there
  // before must not answer it.
  const ARM_DELAY = 600;
  let armed = $state<string>();
  $effect(() => {
    const key = requestKey;
    armed = undefined;
    if (!key) return;
    const timer = setTimeout(() => (armed = key), ARM_DELAY);
    return () => clearTimeout(timer);
  });
  let answering = false;
  async function answer(allow: boolean) {
    if (!request || answering) return;
    answering = true;
    try {
      if (!(await chats.answer(request.conversation, request.callId, allow))) {
        toasts.show(permissionWords("gone"));
      }
    } catch (e) {
      showError(e);
    } finally {
      answering = false;
    }
  }

  export function add(list: Iterable<File>) {
    if (!draftFiles.add(id, list)) toasts.show(t("too_many_files", { n: MAX_FILES }), "danger");
  }

  function paste(e: ClipboardEvent) {
    // A dialog over the chat has its own fields; the goal window takes files too.
    if (goalWindow === null && (e.target as Element).closest?.("dialog")) return;
    const found = pasted(e.clipboardData);
    if (!found.length) return;
    e.preventDefault();
    add(found);
  }

  /** From the label above the field, which leaves with the mode: the focus goes on to the field. */
  function leaveCopilot() {
    conversations
      .setCopilot(id, false)
      .then(async () => {
        await tick();
        // On a phone, the focus would raise the keyboard.
        if (!touch) area?.focus();
      })
      .catch(showError);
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

<VoiceDock
  {problem}
  detail={call?.detail ?? ""}
  onretry={() => (call ? call.retry() : void voice.begin(id))}
  onsettings={() => router.navigate("/settings/voice")}
/>
{#if request}
  <div class="approval-dock" inert={armed !== requestKey || !connected}>
    <VoiceApproval
      {request}
      more={pendingRequests().filter((p) => p.conversation === id).length - 1}
      onanswer={(allow) => void answer(allow)}
      onlook={() => ui.review(requestKey)}
    />
  </div>
{/if}

<form
  class="prompt-shell"
  class:in-call={call}
  data-call={call?.state}
  class:is-expanded={expanded}
  class:is-plan={plan}
  class:is-copilot={copilot}
  onsubmit={(e) => {
    e.preventDefault();
    void send();
  }}
>
  {#if copilot}
    <div class="modes">
      <button
        type="button"
        class="mode-label"
        aria-label={t("copilot_off")}
        title={t("copilot_off")}
        disabled={!connected || !canCopilot}
        onclick={leaveCopilot}
      >
        <Icon name="copilot" size={13} />
        {t("copilot_label")}
        <Icon name="close" size={12} />
      </button>
    </div>
  {/if}
  {#if files.length}
    <div class="prompt-attachments files"><AttachmentList {id} {files} {sending} /></div>
  {/if}
  {#if call}
    <VoicePrompt
      {call}
      {bot}
      {plan}
      {keyboard}
      onkeyboard={() => {
        keyboard = !keyboard;
        menu = null;
      }}
      input={engineName(voice.status?.input, voice.status?.listens ?? "tinyasr")}
      output={engineName(voice.status?.output, "pocket")}
    />
  {/if}
  <div class="written" class:gone={call && !keyboard}>
  <div class="prompt-ta-wrap">
    <textarea
      class="prompt-ta"
      bind:this={area}
      data-composer
      bind:value={() => text, (v) => draftFiles.setText(id, v)}
      rows="1"
      readonly={sending}
      aria-label={t("reply", { bot })}
      aria-controls={open ? listId : undefined}
      aria-activedescendant={open ? `${listId}-${current}` : undefined}
      placeholder={copilot ? t("copilot_hint") : t("reply_hint")}
      enterkeyhint={touch ? "enter" : "send"}
      oninput={track}
      onkeyup={track}
      onclick={track}
      onblur={() => {
        if (menu === "mention") menu = null;
      }}
      onkeydown={(e) => {
        // The open list takes Enter: it does not send.
        if (onlist(e)) return;
        if (!sends(e, touch)) return;
        e.preventDefault();
        void send();
      }}></textarea>
    <button
      type="button"
      class="ghost-tool prompt-expand"
      aria-label={expanded ? t("collapse") : t("expand")}
      title={expanded ? t("collapse") : t("expand")}
      aria-pressed={expanded}
      onclick={() => (expanded = !expanded)}
    >
      <Icon name={expanded ? "collapse" : "expand"} size={14} />
    </button>
  </div>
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
  <div class="prompt-bar">
    <div class="prompt-left">
      <button
        type="button"
        class="ghost-tool sq"
        class:is-open={menu === "add"}
        aria-label={t("add")}
        title={t("add")}
        data-popup-key
        aria-haspopup="dialog"
        aria-expanded={menu === "add"}
        onclick={() => (menu = menu === "add" ? null : "add")}
      >
        <Icon name="plus" size={16} />
      </button>
      <span class="prompt-sep" aria-hidden="true"></span>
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
    <div class="prompt-right">
    {#if canVoice && !call}
      <!-- Called from the click itself: the browser only opens the microphone then. -->
      <button
        type="button"
        class="ghost-tool sq"
        aria-label={t("talk")}
        title={t("talk")}
        onclick={() => void voice.begin(id)}
      >
        <Icon name="mic" size={16} />
      </button>
    {/if}
    <button
      class="send-pill"
      class:stoppable
      class:is-stop={stoppable}
      class:is-ready={!stoppable && ready}
      class:is-empty={!stoppable && !ready}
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
        <Icon name="arrow-up" size={16} />
      {/if}
    </button>
    </div>
  </div>
  </div>
  {#if open}
    <MentionList id={listId} {entries} active={current} onpick={(e) => void pick(e)} />
  {/if}
  {#if menu === "add"}
    <AddMenu
      plan={canPlan ? plan : undefined}
      copilot={canCopilot ? copilot : undefined}
      goal={canGoal ? !goal : undefined}
      ongoal={() => {
        menu = null;
        goalWindow = goalCommand(text)?.rest ?? text.trim();
      }}
      ontoggleplan={() => {
        menu = null;
        conversations.setPlan(id, !plan).catch(showError);
      }}
      ontogglecopilot={() => {
        menu = null;
        conversations.setCopilot(id, !copilot).catch(showError);
      }}
      onclose={() => (menu = null)}
      onattach={() => {
        menu = null;
        picker.click();
      }}
    />
  {/if}
</form>

{#if goalWindow !== null}
  <GoalWindow
    {id}
    objective={goalWindow}
    {files}
    onattach={() => picker.click()}
    onclose={() => (goalWindow = null)}
    onstarted={(sent) => {
      goalWindow = null;
      draftFiles.setText(id, "");
      draftFiles.remove(id, sent);
      onsent();
    }}
  />
{/if}

<style>
  .prompt-shell {
    position: relative;
    display: flex;
    flex-direction: column;
    width: 100%;
    margin: 0;
    border: 1px solid var(--prompt-border);
    border-radius: var(--prompt-radius);
    background: var(--prompt-bg);
    box-shadow: var(--prompt-shadow);
    transition: border-color var(--dur-fast) ease;
  }
  .prompt-shell:focus-within {
    border-color: var(--prompt-border-focus);
  }
  .prompt-shell.is-plan,
  .prompt-shell.is-plan:focus-within {
    border-color: var(--plan-border);
  }
  .prompt-shell.is-plan:focus-within {
    border-color: var(--plan-border-focus);
  }
  .prompt-shell.is-copilot,
  .prompt-shell.is-copilot:focus-within {
    border-color: var(--copilot-border);
  }
  .prompt-shell.is-copilot:focus-within {
    border-color: var(--copilot);
  }
  /* Above the field, so that the whole tap area of the label answers. */
  .modes {
    position: relative;
    z-index: 1;
    display: flex;
    padding: var(--space-2) 10px 0;
  }
  .mode-label {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 24px;
    padding: 0 var(--space-2);
    border: 1px solid var(--copilot-border);
    border-radius: var(--radius-pill);
    background: var(--copilot-soft);
    color: var(--copilot-text);
    font-size: var(--text-xs);
    font-weight: 600;
    cursor: pointer;
  }
  .mode-label::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: max(100%, var(--touch-target));
    height: var(--touch-target);
    transform: translate(-50%, -50%);
  }
  .mode-label:focus-visible {
    outline: var(--focus-width) solid var(--copilot);
    outline-offset: var(--focus-offset);
  }
  .mode-label:disabled {
    opacity: 0.6;
    cursor: default;
  }
  /* A call: the frame says who has the floor; a mode, then trouble, come first. */
  .prompt-shell.in-call[data-call] {
    border-color: var(--accent);
  }
  .prompt-shell.in-call[data-call="thinking"],
  .prompt-shell.in-call[data-call="bot_speaking"] {
    border-color: var(--success);
  }
  .prompt-shell.in-call[data-call="muted"] {
    border-color: var(--border-strong);
  }
  .prompt-shell.in-call.is-plan[data-call] {
    border-color: var(--plan);
  }
  .prompt-shell.in-call.is-copilot[data-call] {
    border-color: var(--copilot);
  }
  .prompt-shell.in-call[data-call="tool"],
  .prompt-shell.in-call.is-plan[data-call="tool"],
  .prompt-shell.in-call.is-copilot[data-call="tool"] {
    border-color: var(--accent-warn);
  }
  .prompt-shell.in-call[data-call="error"],
  .prompt-shell.in-call.is-plan[data-call="error"],
  .prompt-shell.in-call.is-copilot[data-call="error"] {
    border-color: var(--danger);
  }
  .written {
    display: contents;
  }
  /* Hidden, not removed: the draft, the caret and the files stay. */
  .written.gone {
    display: none;
  }
  .in-call .written:not(.gone) {
    display: block;
    border-top: 1px solid var(--border);
  }
  .prompt-right {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: var(--space-2);
  }
  .prompt-attachments {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 10px 14px 0;
  }
  .prompt-ta-wrap {
    position: relative;
    display: flex;
    align-items: flex-start;
  }
  .prompt-ta {
    field-sizing: content;
    width: 100%;
    min-height: var(--prompt-min-h);
    max-height: var(--prompt-max-h);
    padding: 12px 42px 6px 15px;
    border: 0;
    border-radius: 0;
    outline: none;
    background: transparent;
    color: var(--text-1);
    resize: none;
    font-size: 14px;
    line-height: 1.5;
    overflow-y: auto;
  }
  .prompt-ta::placeholder {
    color: var(--text-3);
  }
  .prompt-shell.is-expanded .prompt-ta {
    min-height: 30dvh;
    max-height: var(--prompt-expanded-h);
  }
  @media (pointer: coarse), (max-width: 799px) {
    .prompt-ta {
      font-size: var(--text-field);
    }
  }
  .ghost-tool.prompt-expand {
    position: absolute;
    top: 9px;
    right: 10px;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: 7px;
    display: grid;
    place-items: center;
    background: transparent;
    color: var(--text-3);
    transition: background-color var(--dur-fast) ease, color var(--dur-fast) ease;
  }
  .prompt-expand::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: var(--touch-target);
    height: var(--touch-target);
    transform: translate(-50%, -50%);
  }
  .prompt-expand:hover,
  .prompt-expand:focus-visible {
    background: var(--surface-hover);
    color: var(--text-1);
  }
  .prompt-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    min-width: 0;
    padding: 4px 10px 9px;
    border: 0;
  }
  .prompt-left {
    display: flex;
    align-items: center;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }
  .prompt-sep {
    flex-shrink: 0;
    width: 1px;
    height: 14px;
    margin: 0 3px;
    background: var(--border);
  }
  .ghost-tool {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    height: 32px;
    padding: 0 9px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text-2);
    font-size: 12.5px;
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
    transition: background-color var(--dur-fast) ease, color var(--dur-fast) ease;
  }
  .ghost-tool::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: max(100%, var(--touch-target));
    height: var(--touch-target);
    transform: translate(-50%, -50%);
  }
  .ghost-tool.sq {
    justify-content: center;
    flex-shrink: 0;
    width: 32px;
    padding: 0;
  }
  .ghost-tool:hover,
  .ghost-tool.is-open,
  .ghost-tool[aria-expanded="true"] {
    background: var(--surface-hover);
    color: var(--text-1);
  }
  .ghost-tool:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .send-pill {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: 34px;
    height: 34px;
    padding: 0;
    border: 0;
    border-radius: 999px;
    cursor: pointer;
    transition: background-color var(--dur-fast) ease, color var(--dur-fast) ease;
  }
  .send-pill::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 50%;
    width: 40px;
    height: 40px;
    transform: translate(-50%, -50%);
  }
  .send-pill.is-ready,
  .send-pill.is-stop {
    background: var(--inv-bg);
    color: var(--inv-ink);
  }
  .send-pill.is-ready:hover,
  .send-pill.is-stop:hover {
    background: var(--inv-bg-hover);
  }
  .send-pill.is-empty {
    background: var(--surface-hover);
    color: var(--text-3);
    cursor: default;
  }
  .send-pill:disabled {
    cursor: default;
  }
  @media (max-width: 799px) {
    .ghost-tool.sq {
      width: 34px;
      height: 34px;
    }
    .send-pill {
      width: 36px;
      height: 36px;
    }
  }
</style>
