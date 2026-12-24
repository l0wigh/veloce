<script lang="ts">
  import { untrack } from "svelte";
  import { isOne } from "../../lib/i18n";
  import { chats, conversations, overview, pendingRequests, session, ui } from "../../lib/stores";
  import { awaited, lastReply } from "../../lib/stores/transcript";
  import {
    Avatar,
    BotFrame,
    Button,
    Chip,
    confirm,
    EmptyState,
    Modal,
    PixelIcon,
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
  import { waitsForAnswer } from "./goals";
  import Composer from "./Composer.svelte";
  import { compaction } from "../../lib/ui/compact";
  import { carriesFiles } from "./files";
  import { floating } from "./floating.svelte";
  import InfoCard from "./InfoCard.svelte";
  import { t } from "./messages";
  import { follows } from "./scroll";
  import { lastChange } from "./tools";
  import Thread from "./Thread.svelte";
  import { undone } from "./undone.svelte";

  let { params }: { params: { id: string } } = $props();
  const id = $derived(Number(params.id));

  $effect(() => void chats.open(id));
  // Again once read and at the end of a turn, which closes what it left open.
  $effect(() => {
    void [chats.views[id]?.loading, chats.views[id]?.running];
    const tasks = overview.get(id)?.tasks;
    if (tasks) untrack(() => chats.follow(id, tasks));
  });

  const view = $derived(chats.views[id]);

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
  let compact = $state(false);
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
    if (scroller) scroller.scrollTop = scroller.scrollHeight;
  };
  function toLatest() {
    pinned = true;
    bottom();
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
  {compact}
  onInfo={bot ? () => showInfo(!info) : undefined}
  infoOpen={info}
  bind:element={island}
>
  {#snippet leading()}
    {#if bot}
      <BotFrame size={compact ? "xs" : "sm"} {bot}>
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
    onscroll={(e) => {
      const box = e.currentTarget;
      pinned = follows(pinned, lastTop, box);
      lastTop = box.scrollTop;
      compact = compaction(compact, box.scrollTop);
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
        <Thread
          {view}
          {bot}
          {folder}
          {running}
          expected={expected}
          {undoable}
          {undoing}
          onundo={undo}
        />
      {/if}
    </div>
  </div>

  <div class="footer" {@attach clearance}>
    <div class="column">
      {#if !pinned}
        <div class="latest"><Button small onclick={toLatest}><PixelIcon name="down" /> {t("latest")}</Button></div>
      {/if}
      <!-- The floating cards open above this stack. -->
      <div class="floats">
        {#if view && !view.error}
          {#key id}<CallsBar items={view.items} />{/key}
        {/if}
        {#if conversation && view && !view.error}
          <GoalBar
            {id}
            {bot}
            goal={conversation.goal_state}
            awaiting={waitsForAnswer(conversation.awaiting_answer, running)}
          />
        {/if}
        {#if conversation && !view.error && session.can("message.send")}
          <Composer
            bind:this={composer}
            {id}
            {bot}
            {running}
            reasoning={conversation.reasoning}
            model={chosen(conversation)}
            plan={conversation.plan ?? false}
            goal={["running", "paused", "reported"].includes(conversation.goal_state?.phase ?? "")}
            onsent={toLatest}
          />
        {/if}
      </div>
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
      calc(var(--footer-height, 0px) + var(--space-3));
  }
  @media (min-width: 800px) {
    .scroll {
      padding: var(--island-clear, 18px) var(--space-5)
        calc(var(--footer-height, 0px) + var(--space-3));
    }
  }
  .column {
    display: flex;
    flex-direction: column;
    gap: 14px;
    width: 100%;
    max-width: var(--column-width);
    margin: 0 auto;
  }
  /* The prompt floats over the thread, on its fade: the fade hides what scrolls under it. */
  .footer {
    position: absolute;
    right: 0;
    bottom: 0;
    left: 0;
    z-index: 2;
    padding: var(--fade-height) var(--space-5) var(--space-3);
    background: var(--fade-bottom);
    pointer-events: none;
  }
  @media (max-width: 799px) {
    .footer {
      padding: 22px var(--space-4) max(var(--space-3), env(safe-area-inset-bottom));
    }
  }
  .footer .column {
    gap: var(--space-2);
    max-width: 760px;
    pointer-events: auto;
  }
  .floats {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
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
  .approval:active {
    transform: translateY(var(--press-depth, 1px));
  }
  .latest {
    display: flex;
    justify-content: center;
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
