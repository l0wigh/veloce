<script lang="ts">
  // Mounted by the shell once, above every screen. Nothing here may approve by
  // accident: no autofocus on Allow, Escape only hides, a new request is inert
  // for a moment, and Allow waits until the whole request has been on screen.
  import { untrack } from "svelte";
  import { isOne } from "../../lib/i18n";
  import { chats, conversations, pendingRequests, session, ui } from "../../lib/stores";
  import { copyOf, type Turn } from "../../lib/stores/transcript";
  import {
    Avatar, BotFrame, Button, Chip, Modal, showError, toasts, Notice,
  } from "../../lib/ui";
  import { botLabel, describe, title } from "../chat/tools";
  import { explains } from "../setup/chat/first";
  import PermissionNote from "../setup/chat/PermissionNote.svelte";
  import { flow } from "../setup/flow.svelte";
  import { externalName } from "../chat/toolkit";
  import { missing } from "./input";
  import { t } from "./messages";
  import { judgeOf, keyOf, pick, remaining } from "./queue";
  import { why } from "./reasons";
  import ToolInput from "./ToolInput.svelte";
  import { visible } from "./visible";

  const ARM_DELAY = 600;

  let armed = $state(false);
  let seen = $state(false);
  let sending = $state(false);
  let now = $state(Date.now());

  const currentKey = $derived(ui.permissionKey);
  const pending = $derived(pendingRequests());
  const current = $derived(pending.find((p) => keyOf(p) === currentKey));
  const turns = $derived(
    current
      ? // A bot in the background may ask from a conversation that is not open here.
        ((chats.views[current.conversation]?.items ?? []).filter((i) => i.kind === "turn") as Turn[])
      : [],
  );
  const checker = $derived(current ? judgeOf(turns, current.callId) : undefined);
  const conversationTitle = $derived(
    current
      ? conversations.get(current.conversation)?.title ||
          chats.views[current.conversation]?.conversation?.title ||
          t("untitled")
      : "",
  );
  // The summary is "<tool> <what it touches>".
  const target = $derived(
    current?.summary.startsWith(`${current.name} `)
      ? current.summary.slice(current.name.length + 1)
      : (current?.summary ?? ""),
  );

  /** A tool of an MCP server: its server is named, and it can be allowed for good. */
  const external = $derived(current ? externalName(current.name) : null);
  const details = $derived(current ? missing(current.name, current.args) : "complete");

  // The window never opens by itself. A lost connection empties the list for a
  // moment: only the request that was being read brings the window back.
  let interrupted: string | undefined;
  $effect(() => {
    const keys = pending.map(keyOf);
    if (!ui.permissionsOpen) {
      if (interrupted && keys.includes(interrupted)) untrack(() => ui.review(interrupted));
      return;
    }
    untrack(() => {
      const next = pick(pending, currentKey);
      interrupted = next ? undefined : currentKey;
      if (next) ui.permissionKey = keyOf(next);
      else ui.permissionsOpen = false;
    });
  });

  function hide() {
    ui.permissionsOpen = false;
  }

  // Each request, each time it shows, starts inert and unread.
  $effect(() => {
    void currentKey;
    armed = false;
    seen = false;
    if (!ui.permissionsOpen) return;
    const arm = setTimeout(() => (armed = true), ARM_DELAY);
    now = Date.now();
    const tick = setInterval(() => (now = Date.now()), 1000);
    return () => {
      clearTimeout(arm);
      clearInterval(tick);
    };
  });

  /** Sets `seen` once the end of the request has been visible. */
  const watchEnd = (box: HTMLElement) => {
    const check = () => {
      // Not laid out yet: nothing has been seen.
      if (box.clientHeight && box.scrollTop + box.clientHeight >= box.scrollHeight - 4) seen = true;
    };
    const observer = new ResizeObserver(check);
    observer.observe(box);
    for (const child of box.children) observer.observe(child);
    box.addEventListener("scroll", check, { passive: true });
    return () => {
      observer.disconnect();
      box.removeEventListener("scroll", check);
    };
  };

  async function answer(allow: boolean, always = false) {
    if (!current || !armed || sending) return;
    sending = true;
    const { conversation, callId } = current;
    try {
      if (!(await chats.answer(conversation, callId, allow, always))) {
        toasts.show(t("gone"));
      }
      // The first request was answered: its explanation is done with.
      if (explains(flow.saved, conversation)) flow.set({ permissionSeen: true });
    } catch (e) {
      showError(e);
    } finally {
      sending = false;
    }
  }
</script>

{#if ui.permissionsOpen && current}
  <div class="window">
  <Modal title={t("title")} onclose={hide}>
    {#key currentKey}
      <div class="who">
        <BotFrame size="lg" bot={copyOf(current.bot)?.bot ?? current.bot}><Avatar bot={copyOf(current.bot)?.bot ?? current.bot} state="permission" size={28} /></BotFrame>
        <div class="names">
          <strong>{t("wants", { bot: botLabel(current.bot) })}</strong>
          <span class="action">{visible(title(describe(current.name, current.args)), true)}</span>
          <span class="muted small">{t("in_conversation", { title: visible(conversationTitle) })}</span>
        </div>
        {#if current.expiresAt}
          <Chip tone="warn">
            {t("time_left", { time: remaining(current.expiresAt, now) })}
          </Chip>
        {/if}
      </div>

      <div class="request" {@attach watchEnd}>
        <div class="stack">
          <div>
            <div class="label">{t("why")}</div>
            <div>{why(current.reason)}</div>
            {#if checker}<div class="muted">{t("checker", { reason: visible(checker) })}</div>{/if}
          </div>
          <div>
            <div class="label">{t("target")}</div>
            <pre>{visible(target, true)}</pre>
          </div>
          {#if external}
            <p class="muted small">{t("server_note", { server: visible(external.server, true) })}</p>
          {/if}
          <ToolInput name={current.name} args={current.args} />
          {#if details !== "complete"}
            <Notice tone="danger" role="alert">
              {t(details === "refuse" ? "content_missing" : "details_missing")}
            </Notice>
          {/if}
        </div>
      </div>

      <p class="muted small" role="status">
        {#if current.expiresAt && now >= current.expiresAt * 1000}
          {t("time_up")}
        {:else if !seen}
          {t("read_all")}
        {:else}
          {t("no_answer")}
        {/if}
      </p>
      {#if pending.length > 1}
        <p class="more">
          {t(isOne(pending.length - 1) ? "more_one" : "more_other", { n: pending.length - 1 })}
        </p>
      {/if}

      <div class="buttons">
        <Button
          variant="danger"
          disabled={!armed || sending || session.status !== "open"}
          onclick={() => answer(false)}
        >
          {t("deny")}
        </Button>
        <Button
          variant="primary"
          disabled={!armed || !seen || details === "refuse" || sending || session.status !== "open"}
          onclick={() => answer(true)}
        >
          {t("allow")}
        </Button>
      </div>
      {#if external && session.can("permission.answer")}
        <div class="always">
          <Button
            block
            disabled={!armed || !seen || details === "refuse" || sending || session.status !== "open"}
            onclick={() => answer(true, true)}
          >
            {t("always")}
          </Button>
          <p class="muted small">
            {t("always_hint", { tool: visible(title(describe(current.name, current.args)), true) })}
          </p>
        </div>
      {/if}
      <!-- Below the buttons: it neither delays nor hides them. -->
      {#if explains(flow.saved, current.conversation)}
        <div class="first"><PermissionNote bot={current.bot} /></div>
      {/if}
    {/key}
  </Modal>
  </div>
{/if}

<style>
  .who {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    margin-bottom: var(--space-3);
  }
  .names {
    display: flex;
    flex: 1;
    min-width: 0;
    flex-direction: column;
    overflow-wrap: anywhere;
  }
  .action {
    font-size: var(--text-lg);
    font-weight: 600;
  }
  .small {
    font-size: var(--text-xs);
  }
  /* The request is the only part that scrolls: the buttons stay in sight. */
  .window :global(.content) {
    max-height: calc(100dvh - 2 * var(--space-4) - 2 * var(--hairline));
  }
  .window :global(.body) {
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
  .window :global(.body > *) {
    flex-shrink: 0;
  }
  .window :global(.body > .request) {
    flex-shrink: 1;
  }
  .request {
    min-height: var(--code-min-height);
    overflow-y: auto;
  }
  .label {
    margin-bottom: var(--space-1);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  pre {
    margin: 0;
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    white-space: break-spaces;
    overflow-wrap: anywhere;
    direction: ltr;
    unicode-bidi: bidi-override;
  }
  p {
    margin-top: var(--space-3);
  }
  .more {
    color: var(--warn-text);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .always,
  .first {
    margin-top: var(--space-3);
  }
  .always p {
    margin-top: var(--space-1);
  }
  .buttons {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--space-3);
    margin-top: var(--space-3);
  }
</style>
