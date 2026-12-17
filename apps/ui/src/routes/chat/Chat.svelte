<script lang="ts">
  import { untrack } from "svelte";
  import { chats, client, conversations, session } from "../../lib/stores";
  import { awaited, lastReply } from "../../lib/stores/transcript";
  import {
    Avatar,
    Button,
    Chip,
    confirm,
    EmptyState,
    Markdown,
    Modal,
    PageHeader,
    showError,
    Spinner,
  } from "../../lib/ui";
  import { router } from "../../lib/router/router.svelte";
  import type { Conversation } from "../../lib/proto/Conversation";
  import type { Undone } from "../../lib/proto/Undone";
  import { visible } from "../permissions/visible";
  import Composer from "./Composer.svelte";
  import { carriesFiles } from "./files";
  import { t } from "./messages";
  import { follows } from "./scroll";
  import { lastChange } from "./tools";
  import TurnView from "./TurnView.svelte";
  import { undone } from "./undone.svelte";
  import UserFiles from "./UserFiles.svelte";

  let { params }: { params: { id: string } } = $props();
  const id = $derived(Number(params.id));

  $effect(() => void chats.open(id));
  const view = $derived(chats.views[id]);
  const conversation = $derived(view?.conversation);
  const bot = $derived(conversation?.bot ?? "");
  const running = $derived(view?.running ?? false);
  const waiting = $derived(chats.pending.some((p) => p.conversation === id));
  const heading = $derived(
    conversations.get(id)?.title || conversation?.title || t("untitled"),
  );
  const folder = $derived(conversation?.folder ?? session.info?.default_folder ?? "");
  const lastItem = $derived(view?.items.at(-1));
  const expected = $derived(view ? awaited(view) : []);
  const answering = $derived(
    view?.items.some((i) => i.kind === "turn" && i.status === "running") ?? false,
  );

  // Only the last reply can be undone, and only if it changed files.
  const change = $derived.by(() => {
    const turn = view && lastReply(view);
    return turn ? lastChange(turn) : null;
  });
  const undoable = $derived(
    !running && change !== null && !undone.has(id, change) && session.can("turn.undo"),
  );
  let undoing = $state(false);
  let report = $state.raw<Undone | null>(null);

  async function undo() {
    const key = change;
    if (key === null) return;
    const ok = await confirm({
      title: t("undo_title"),
      message: t("undo_message"),
      confirmLabel: t("undo_confirm"),
      danger: true,
    });
    if (!ok) return;
    undoing = true;
    try {
      report = await chats.undo(id);
      undone.add(id, key);
    } catch (e) {
      showError(e);
    } finally {
      undoing = false;
    }
  }

  const chosen = ({ provider, model }: Conversation) =>
    provider && model ? { provider, model } : undefined;

  async function useBotModel() {
    try {
      await conversations.setModel(id, undefined);
      chats.open(id);
    } catch (e) {
      showError(e);
    }
  }

  // Files may be dropped anywhere on the conversation, once it can be answered.
  let composer = $state<ReturnType<typeof Composer>>();
  let dragging = $state(false);

  function over(e: DragEvent) {
    if (!composer || !carriesFiles(e.dataTransfer)) return;
    e.preventDefault();
    dragging = true;
  }
  function drop(e: DragEvent) {
    dragging = false;
    if (!composer || !carriesFiles(e.dataTransfer)) return;
    e.preventDefault();
    composer.add(e.dataTransfer!.files);
  }
  /** A file that misses the zone must not replace the page. */
  const keep = (e: DragEvent) => carriesFiles(e.dataTransfer) && e.preventDefault();

  let pinned = $state(true);
  let lastTop = 0;
  let scroller: HTMLElement | undefined;

  const bottom = () => {
    if (scroller) scroller.scrollTop = scroller.scrollHeight;
  };
  function toLatest() {
    pinned = true;
    bottom();
  }

  const autoscroll = (box: HTMLElement) => {
    scroller = box;
    // The content grows as the reply streams in, the box shrinks with the keyboard.
    const observer = new ResizeObserver(() => untrack(() => pinned) && bottom());
    observer.observe(box);
    observer.observe(box.firstElementChild!);
    return () => observer.disconnect();
  };
</script>

<PageHeader title={heading} back="/">
  {#snippet leading()}
    {#if bot}
      <Avatar {bot} state={waiting ? "permission" : running ? "stream" : "idle"} />
    {/if}
  {/snippet}
  {#snippet actions()}
    {#if waiting}
      <Chip tone="accent">{t("waiting_you")}</Chip>
    {:else if running}
      <Chip tone="accent">{t("working")}</Chip>
    {/if}
  {/snippet}
</PageHeader>

<svelte:window ondragover={keep} ondrop={keep} ondragend={() => (dragging = false)} />

<!-- The button of the composer does the same without a pointer. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="zone"
  ondragover={over}
  ondragleave={(e) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) dragging = false;
  }}
  ondrop={drop}
>
  {#if dragging}
    <div class="drop" role="status">{t("drop_here")}</div>
  {/if}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div
    class="scroll"
    {@attach autoscroll}
    onscroll={(e) => {
      const box = e.currentTarget;
      pinned = follows(pinned, lastTop, box);
      lastTop = box.scrollTop;
    }}
    onclick={(e) => {
      // Opening details is reading: stay there.
      if ((e.target as Element).closest("summary")) pinned = false;
    }}
  >
    <div class="column">
      {#if !view || (view.loading && view.items.length === 0)}
        <div class="center"><Spinner size={28} /></div>
      {:else if view.error}
        <EmptyState title={t("load_failed")} message={view.error}>
          <Button variant="primary" onclick={() => chats.open(id)}>{t("retry")}</Button>
          <!-- A provider removed since it was chosen must not lock the conversation. -->
          {#if conversations.get(id)?.model && session.can("conversation.set_model")}
            <Button onclick={useBotModel}>{t("use_bot_model")}</Button>
          {/if}
          <a href="/" onclick={router.follow}>{t("back_list")}</a>
        </EmptyState>
      {:else}
        {#if bot}<p class="where muted mono">{bot} · {folder}</p>{/if}
        {#if view.summary}
          <details class="summary">
            <summary>{t("summarized")}</summary>
            <Markdown source={view.summary} />
          </details>
        {/if}
        {#each view.items as item (item.key)}
          {#if item.kind === "user"}
            {#if item.files}<UserFiles files={item.files} />{/if}
            {#if item.text}<div class="user">{item.text}</div>{/if}
          {:else if item.kind === "turn"}
            <TurnView turn={item} awaited={item.status === "running" ? expected : []} />
          {:else}
            <p class="notice" class:error={item.kind === "error"} role="status">
              {item.kind === "error" ? t("failed_turn") : t("warning")} : {visible(item.message)}
            </p>
          {/if}
        {:else}
          <EmptyState title={t("ready")} message={t("ready_folder", { bot, folder })}>
            <Avatar {bot} size={56} />
          </EmptyState>
        {/each}
        {#if running && lastItem?.kind === "user" && !answering}
          <p class="muted row"><Spinner size={12} />{t("thinking_wait", { bot })}</p>
        {/if}
        {#if undoable}
          <div><Button small busy={undoing} onclick={undo}>{t("undo")}</Button></div>
        {/if}
      {/if}
    </div>
  </div>

  <div class="footer">
    <div class="column">
      {#if !pinned}
        <div class="latest"><Button small onclick={toLatest}>↓ {t("latest")}</Button></div>
      {/if}
      {#if session.status !== "open"}
        <div class="offline" role="status">
          <Spinner size={14} />
          <span>{t("offline")}</span>
          <Button small onclick={() => client.wake()}>{t("retry_now")}</Button>
        </div>
      {/if}
      {#if conversation && !view.error && session.can("message.send")}
        <Composer
          bind:this={composer}
          {id}
          {bot}
          {running}
          reasoning={conversation.reasoning}
          model={chosen(conversation)}
          onsent={toLatest}
        />
      {/if}
    </div>
  </div>

</div>

{#if report}
  <Modal title={t("undo_report")} onclose={() => (report = null)}>
    <div class="stack report">
      {#if report.restored.length === 0 && report.skipped.length === 0}
        <p>{t("nothing_undone")}</p>
      {/if}
      {#each ["restored", "skipped"] as const as kind (kind)}
        {#if report[kind].length}
          <h3>{t(kind)}</h3>
          <ul class="mono">
            {#each report[kind] as path (path)}<li>{visible(path)}</li>{/each}
          </ul>
        {/if}
      {/each}
    </div>
  </Modal>
{/if}

<style>
  .zone {
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .drop {
    position: absolute;
    inset: var(--v-space-2);
    z-index: 1;
    display: grid;
    place-items: center;
    border: 2px dashed var(--v-accent);
    border-radius: var(--v-radius-lg);
    background: var(--v-accent-soft);
    font-size: var(--v-text-lg);
    pointer-events: none;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    padding: var(--v-space-4);
  }
  .column {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-4);
    width: 100%;
    max-width: 780px;
    margin: 0 auto;
  }
  .footer {
    flex-shrink: 0;
    padding: var(--v-space-2) var(--v-space-4) max(var(--v-space-3), env(safe-area-inset-bottom));
  }
  .footer .column {
    gap: var(--v-space-2);
  }
  .latest {
    display: flex;
    justify-content: center;
  }
  .offline {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
    font-size: var(--v-text-sm);
    color: var(--v-danger);
  }
  .offline span {
    flex: 1;
  }
  .center {
    display: flex;
    justify-content: center;
    padding: var(--v-space-6);
  }
  .where {
    font-size: var(--v-text-xs);
    overflow-wrap: anywhere;
    text-align: center;
  }
  .summary summary {
    min-height: var(--v-touch);
    cursor: pointer;
    color: var(--v-subtle);
    font-size: var(--v-text-xs);
    text-align: center;
  }
  .user {
    align-self: flex-end;
    width: fit-content;
    max-width: 94%;
    padding: calc(var(--v-space-2) + 2px) calc(var(--v-space-3) + 2px);
    border-radius: var(--v-radius-bubble);
    border-bottom-right-radius: var(--v-radius-tail);
    background: var(--v-surface-2);
    font-size: var(--v-text);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .notice {
    padding: var(--v-space-3);
    border-radius: var(--v-radius-sm);
    background: var(--v-accent-soft);
    overflow-wrap: anywhere;
  }
  .error {
    background: var(--v-danger-soft);
    color: var(--v-danger);
  }
  .report h3 {
    font-size: var(--v-text-sm);
  }
  .report ul {
    margin: 0;
    padding-left: var(--v-space-5);
    font-size: var(--v-text-sm);
    overflow-wrap: anywhere;
  }
</style>
