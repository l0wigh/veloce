<script lang="ts">
  import { untrack } from "svelte";
  import { isOne } from "../../lib/i18n";
  import { chats, conversations, overview, pendingRequests, session, ui, voice } from "../../lib/stores";
  import { sidePanel } from "../../lib/stores/sidePanel.svelte";
  import { awaited, lastReply } from "../../lib/stores/transcript";
  import { seen } from "../../lib/voice/seen";
  import {
    Avatar,
    BotFrame,
    Button,
    Chip,
    confirm,
    EmptyState,
    Modal,
    Icon,
    PageHeader,
    showError,
    Spinner,
  } from "../../lib/ui";
  import { router } from "../../lib/router/router.svelte";
  import type { Conversation } from "../../lib/proto/Conversation";
  import type { Undone } from "../../lib/proto/Undone";
  import { keyOf, pick } from "../permissions/queue";
  import { visible } from "../permissions/visible";
  import CallsBar from "./CallsBar.svelte";
  import GoalBar from "./GoalBar.svelte";
  import { goalFree, waitsForAnswer } from "./goals";
  import Composer from "./Composer.svelte";
  import { carriesFiles } from "./files";
  import { floating } from "./floating.svelte";
  import InfoCard from "./InfoCard.svelte";
  import { t } from "./messages";
  import { follows, jumped } from "./scroll";
  import { sideCount } from "./side/derive";
  import SidePanel from "./side/SidePanel.svelte";
  import { provideSide } from "./sideLink";
  import { lastChange } from "./tools";
  import Thread from "./Thread.svelte";
  import { undone } from "./undone.svelte";

  let { params }: { params: { id: string } } = $props();
  const id = $derived(Number(params.id));

  $effect(() => void chats.open(id));
  provideSide((tab, target) => sidePanel.open(params.id, tab, target));
  // Again once read and at the end of a turn, which closes what it left open.
  $effect(() => {
    void [chats.views[id]?.loading, chats.views[id]?.running];
    const tasks = overview.get(id)?.tasks;
    if (tasks) untrack(() => chats.follow(id, tasks));
  });

  const view = $derived(chats.views[id]);

  // A call hears of each change of its conversation.
  $effect(() => {
    const call = voice.call;
    if (call?.conversation !== id) return;
    const now = seen(view, session.status === "open");
    untrack(() => call.follow(now));
  });

  // The human is looking at it: it is read, now and whenever a turn ends meanwhile.
  let foreground = $state(document.visibilityState === "visible");
  $effect(() => {
    const update = () => (foreground = document.visibilityState === "visible");
    document.addEventListener("visibilitychange", update);
    return () => document.removeEventListener("visibilitychange", update);
  });
  const shown = $derived(foreground && !!view && !view.loading);
  // On display, on return to the front, and at the end of a turn (`running` changes).
  $effect(() => {
    if (shown && !view?.running) void conversations.markRead(id);
  });
  // The server says it turned unread while it is shown (a turn of a consulted bot, a goal).
  const unread = $derived(conversations.get(id)?.unread ?? false);
  $effect(() => {
    if (shown && unread) void conversations.markRead(id);
  });
  const conversation = $derived(view?.conversation);
  const bot = $derived(conversation?.bot ?? "");
  const running = $derived(view?.running ?? false);
  const requests = $derived(pendingRequests().filter((p) => p.conversation === id));
  const pending = $derived(requests.length);
  const waiting = $derived(pending > 0);
  const heading = $derived(
    conversations.get(id)?.title || conversation?.title || t("untitled"),
  );
  const folder = $derived(conversation?.folder ?? session.info?.default_folder ?? "");
  /** The last segment of the folder: the whole path is in the info card. */
  const folderName = $derived(folder.replace(/\/+$/, "").split("/").pop() || folder);
  const expected = $derived(view ? awaited(view) : []);
  const sideItems = $derived(view && !view.error ? sideCount(view.items) : 0);
  const sideLabel = $derived(t(isOne(sideItems) ? "panel_one" : "panel_other", { n: sideItems }));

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

  // The top bar shrinks once the thread is scrolled.
  let island = $state<HTMLElement>();

  // The info card: one floating card at a time, the others take its place.
  let info = $state(false);
  $effect(() => {
    const open = floating.open;
    untrack(() => {
      if (open !== "info") info = false;
    });
  });
  const showInfo = (value: boolean) => {
    info = value;
    if (value) floating.open = "info";
    else if (floating.open === "info") floating.open = null;
  };
  $effect(() => () => {
    if (floating.open === "info") floating.open = null;
  });

  function approve() {
    showInfo(false);
    const first = pick(requests);
    ui.review(first && keyOf(first));
  }

  let pinned = $state(true);
  let lastTop = 0;
  let scroller: HTMLElement | undefined;

  const bottom = () => {
    if (!scroller) return;
    scroller.scrollTop = scroller.scrollHeight;
    // Moved by us: the scroll event that follows is not the human going up.
    lastTop = scroller.scrollTop;
  };
  function toLatest() {
    pinned = true;
    bottom();
  }

  /**
   * After a send, the prompt shrinks while the message appears: the browser may
   * move the thread up by itself. It stays at the bottom meanwhile, unless the
   * human takes hold of it or it goes further than that.
   */
  const HOLD = 1000;
  let heldUntil = 0;
  const release = () => (heldUntil = 0);
  function afterSend() {
    heldUntil = performance.now() + HOLD;
    toLatest();
  }

  // A toast pushes the top of the thread down: what is read midway does not move.
  let pushed = untrack(() => ui.islandExtra);
  $effect(() => {
    const delta = ui.islandExtra - pushed;
    pushed = ui.islandExtra;
    if (!delta || !scroller) return;
    if (untrack(() => pinned)) bottom();
    else if (scroller.scrollTop > 0) scroller.scrollTop += delta;
  });

  // The thread scrolls under the floating prompt: it keeps its height as room at the bottom.
  const clearance = (footer: HTMLElement) => {
    const zone = footer.parentElement!;
    const measure = () => {
      zone.style.setProperty("--footer-height", `${footer.offsetHeight}px`);
      // What is read at the bottom stays at the bottom.
      if (pinned) bottom();
    };
    const observer = new ResizeObserver(measure);
    observer.observe(footer);
    measure();
    return () => observer.disconnect();
  };

  const autoscroll = (box: HTMLElement) => {
    scroller = box;
    // The content grows as the reply streams in, the box shrinks with the keyboard.
    const observer = new ResizeObserver(() => untrack(() => pinned) && bottom());
    observer.observe(box);
    observer.observe(box.firstElementChild!);
    return () => observer.disconnect();
  };
</script>

<PageHeader
  title={heading}
  subtitle={bot ? `${bot} · ${folderName}` : undefined}
  back="/"
  backOnDesktop={false}
  onInfo={bot ? () => showInfo(!info) : undefined}
  infoOpen={info}
  bind:element={island}
>
  {#snippet leading()}
    {#if bot}
      <BotFrame size="sm" {bot}>
        <Avatar
          {bot}
          size={12}
          state={waiting ? "permission" : running ? "stream" : "idle"}
        />
      </BotFrame>
    {/if}
  {/snippet}
  {#snippet actions()}
    {#if waiting}
      <button
        type="button"
        class="approval"
        aria-label={t("approval_open")}
        title={t("approval_open")}
        onclick={approve}
      >
        {t(isOne(pending) ? "approval_one" : "approval_other", { n: pending })}
      </button>
    {:else if running}
      <Chip tone="accent">{t("working")}</Chip>
    {/if}
    {#if sideItems > 0}
      <Button
        small
        aria-label={sideLabel}
        title={sideLabel}
        aria-expanded={sidePanel.view(params.id).open}
        onclick={() => sidePanel.toggle(params.id)}
      >
        <Icon name="panel" />
        <span class="wide">{sideLabel}</span>
        <span class="narrow">{sideItems}</span>
      </Button>
    {/if}
  {/snippet}
</PageHeader>

<svelte:window ondragover={keep} ondrop={keep} ondragend={() => (dragging = false)} />

<div class="split">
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
    {#if info && bot}
      <InfoCard {bot} {folder} model={conversation?.model ?? undefined} {island} onclose={() => showInfo(false)} />
    {/if}
    {#if dragging}
      <div class="drop" role="status">{t("drop_here")}</div>
    {/if}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div
      class="scroll"
      {@attach autoscroll}
      onwheel={release}
      ontouchmove={release}
      onpointerdown={release}
      onkeydown={release}
      onscroll={(e) => {
        const box = e.currentTarget;
        if (jumped(lastTop, box)) release();
        pinned = performance.now() < heldUntil || follows(pinned, lastTop, box);
        lastTop = box.scrollTop;
      }}
      onclick={(e) => {
        // Opening details is reading: stay there.
        const target = e.target as Element;
      const box = e.currentTarget;
      // A line that unfolds counts too, once there is something to scroll.
      const unfolds = target.closest('button[aria-expanded="false"]') && box.scrollHeight > box.clientHeight;
      if (target.closest("summary") || unfolds) pinned = false;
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
          <Thread
            {view}
            {bot}
            {folder}
            {running}
            expected={expected}
            {undoable}
            {undoing}
            onundo={undo}
            {waiting}
            onsent={afterSend}
          />
        {/if}
      </div>
    </div>

    <div class="footer prompt-dock" {@attach clearance}>
      <div class="column prompt-col">
        {#if !pinned}
          <div class="latest"><Button small class="scroll-end-btn" onclick={toLatest}><Icon name="down" size={14} /> {t("latest")}</Button></div>
        {/if}
        <!-- The floating cards open above this stack. -->
        <div class="floats">
          <!-- One strip for the goal and the calls; absent while there is neither. -->
          <div class="strip status-pill-above">
            {#if conversation && view && !view.error}
              <GoalBar
                {id}
                {bot}
                goal={conversation.goal_state}
                awaiting={waitsForAnswer(conversation.awaiting_answer, running)}
              />
            {/if}
            {#if view && !view.error}
              {#key id}<CallsBar items={view.items} />{/key}
            {/if}
          </div>
          {#if conversation && !view.error && session.can("message.send")}
            <Composer
              bind:this={composer}
              {id}
              {bot}
              {running}
              reasoning={conversation.reasoning}
              model={chosen(conversation)}
              plan={conversation.plan ?? false}
              copilot={conversation.copilot ?? false}
              goal={!goalFree(conversation.goal_state)}
              onsent={afterSend}
            />
          {/if}
        </div>
      </div>
    </div>

  </div>
  {#if sidePanel.view(params.id).open && view && !view.error}
    <SidePanel id={params.id} items={view.items} />
  {/if}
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
  /* Positioned: below 1024px the side view lies over the thread. */
  .split {
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
  }
  .narrow {
    display: none;
  }
  @media (max-width: 799px) {
    .wide {
      display: none;
    }
    .narrow {
      display: inline;
    }
  }
  .strip {
    position: relative;
    display: flex;
    min-width: 0;
    border: 1px solid var(--border);
    border-radius: 11px;
    background: var(--prompt-bg);
    box-shadow: var(--float-shadow);
  }
  .strip:not(:has(> :global(.frame))) {
    display: none;
  }
  .zone {
    min-width: 0;
    position: relative;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
  }
  .drop {
    position: absolute;
    inset: var(--space-2);
    /* Over the top bar and the prompt. */
    z-index: 4;
    display: grid;
    place-items: center;
    border: 2px dashed var(--accent);
    border-radius: var(--radius-lg);
    background: var(--accent-soft);
    font-size: var(--text-lg);
    pointer-events: none;
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    /* The top bar floats over the thread: the first message starts under it. */
    padding: var(--island-clear, var(--space-4)) var(--space-4)
      max(var(--prompt-clearance-phone), calc(var(--footer-height, 0px) + var(--space-3)));
  }
  @media (min-width: 800px) {
    .scroll {
      padding: var(--island-clear, 18px) var(--space-5)
        max(var(--prompt-clearance), calc(var(--footer-height, 0px) + var(--space-3)));
    }
  }
  .column {
    display: flex;
    flex-direction: column;
    gap: 18px;
    width: 100%;
    max-width: var(--column-width);
    margin: 0 auto;
  }
  /* Floating prompt dock: a fade, never a horizontal separator. */
  .footer {
    position: absolute;
    right: 0;
    bottom: 0;
    left: 0;
    z-index: 25;
    padding: 28px 20px 14px;
    background: var(--prompt-fade);
    pointer-events: none;
  }
  @media (max-width: 799px) {
    .footer {
      padding: 22px 12px var(--prompt-safe-bottom);
    }
  }
  .footer .column {
    position: relative;
    gap: 6px;
    max-width: var(--prompt-max-w);
    pointer-events: auto;
  }
  .floats {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  /* Approvals wait: an amber key, its tap area at 40px. */
  .approval {
    position: relative;
    display: inline-flex;
    align-items: center;
    min-height: var(--touch-sm);
    padding: 0 var(--space-3);
    border: 1px solid color-mix(in srgb, var(--accent-warn) 40%, transparent);
    border-radius: var(--radius-pill);
    background: var(--accent-warn-soft);
    color: var(--accent-warn);
    font-size: var(--text-xs);
    font-weight: 600;
    white-space: nowrap;
    cursor: pointer;
  }
  .approval::after {
    content: "";
    position: absolute;
    top: 50%;
    left: 0;
    right: 0;
    height: var(--touch-target);
    transform: translateY(-50%);
  }
  /* The scroll-end key floats above the prompt, without covering the thread. */
  .latest {
    display: flex;
    justify-content: center;
  }
  .latest :global(.scroll-end-btn) {
    height: 30px;
    padding: 0 11px;
    border: 1px solid var(--border-strong);
    border-radius: 999px;
    background: var(--prompt-bg);
    box-shadow: var(--float-shadow);
    color: var(--text-1);
    font-size: 12px;
    font-weight: 500;
  }
  .center {
    display: flex;
    justify-content: center;
    padding: var(--space-6);
  }
  .report h3 {
    font-size: var(--text-sm);
  }
  .report ul {
    margin: 0;
    padding-left: var(--space-5);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
</style>
