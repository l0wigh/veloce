<script lang="ts">
  import { tick, untrack } from "svelte";
  import { MediaQuery } from "svelte/reactivity";
  import { sidePanel, type SideTab } from "../../../lib/stores/sidePanel.svelte";
  import type { Item } from "../../../lib/stores/transcript";
  import { Button, EmptyState, Icon } from "../../../lib/ui";
  import ArtifactTab from "./ArtifactTab.svelte";
  import CallsTab from "./CallsTab.svelte";
  import CodeTab from "./CodeTab.svelte";
  import { botCalls, changedFiles, lastPlan, pages, sources, unlisted } from "./derive";
  import { t } from "./messages";
  import PlanTab from "./PlanTab.svelte";
  import SourcesTab from "./SourcesTab.svelte";

  // Mounted by Chat.svelte only while it is open: a column on a wide screen (over the
  // thread below 1024px, its parent being positioned), a sheet on a phone.
  let { id, items }: { id: string; items: Item[] } = $props();

  const phone = new MediaQuery("max-width: 799px");
  const view = $derived(sidePanel.view(id));

  // Light lists: they do not read the text that streams in, so a piece of it computes nothing.
  const files = $derived(changedFiles(items));
  const shown = $derived(pages(items));
  const plan = $derived(lastPlan(items));
  const consulted = $derived(sources(items));
  const calls = $derived(botCalls(items));

  const tabs = $derived(
    (
      [
        { tab: "code", n: files.length },
        { tab: "artifact", n: shown.length },
        { tab: "plan", n: plan ? 1 : 0 },
        { tab: "sources", n: consulted.length },
        { tab: "calls", n: calls.length },
      ] satisfies { tab: SideTab; n: number }[]
    ).filter(({ n }) => n > 0),
  );
  const tab = $derived(tabs.some((x) => x.tab === view.tab) ? view.tab : tabs[0]?.tab);
  // The tab shown in place of an empty one is kept: content that comes later must not take its place.
  $effect(() => {
    if (tab && tab !== view.tab) sidePanel.open(id, tab);
  });

  /** What was last looked at in each tab, to come back to it. Not for the lists: it would light up again. */
  const last: Partial<Record<SideTab, string>> = {};
  $effect(() => {
    if (view.tab !== "sources" && view.tab !== "calls") last[view.tab] = view.target;
  });
  const go = (to: SideTab) => sidePanel.open(id, to, last[to]);
  const pick = (target: string) => tab && sidePanel.open(id, tab, target);
  const close = () => sidePanel.close(id);

  let list = $state<HTMLElement>();
  async function arrows(e: KeyboardEvent) {
    const at = tabs.findIndex((x) => x.tab === tab);
    const to = { ArrowRight: at + 1, ArrowLeft: at - 1, Home: 0, End: tabs.length - 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    go(tabs[(to + tabs.length) % tabs.length].tab);
    await tick();
    list?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus();
  }

  // The focus goes back where it was, unless it has moved elsewhere since.
  const opener = document.activeElement as HTMLElement | null;
  const giveBack = (node: HTMLElement) => () => {
    const active = document.activeElement;
    if (opener?.isConnected && (!active || active === document.body || node.contains(active))) {
      opener.focus({ preventScroll: true });
    }
  };

  // The dialog element traps the focus, closes on Escape and veils the page.
  const show = (dialog: HTMLDialogElement) => {
    // A browser may close it by itself; not to be taken for the end of the sheet (a wider screen).
    const closed = () => untrack(close);
    dialog.addEventListener("close", closed);
    dialog.showModal();
    return () => {
      dialog.removeEventListener("close", closed);
      dialog.close();
    };
  };

  /** Escape in the column; not the one that closes a window opened from it. */
  function escape(e: KeyboardEvent) {
    if (e.key !== "Escape" || e.defaultPrevented || (e.target as Element).closest("dialog")) return;
    e.preventDefault();
    e.stopPropagation();
    close();
  }
</script>

{#snippet inside()}
  <div class="head">
    {#if tabs.length}
      <div class="tabs" role="tablist" tabindex="-1" aria-label={t("tabs")} bind:this={list} onkeydown={arrows}>
        {#each tabs as x (x.tab)}
          <button
            type="button"
            role="tab"
            id="side-tab-{x.tab}"
            aria-selected={x.tab === tab}
            aria-controls={x.tab === tab ? "side-content" : undefined}
            tabindex={x.tab === tab ? 0 : -1}
            onclick={() => go(x.tab)}
          >
            {t(`tab_${x.tab}`)}{#if x.tab !== "plan"}<span class="n">{x.n}</span>{/if}
          </button>
        {/each}
      </div>
    {:else}
      <strong>{t("panel")}</strong>
    {/if}
    <Button icon aria-label={t("close")} title={t("close")} onclick={close}><Icon name="close" /></Button>
  </div>
  {#if tab}
    <div class="content" data-scroll role="tabpanel" id="side-content" aria-labelledby="side-tab-{tab}" tabindex="0">
      {#if tab === "code"}
        <CodeTab {files} more={unlisted(items)} target={view.target} onpick={pick} />
      {:else if tab === "artifact"}
        <ArtifactTab pages={shown} target={view.target} onpick={pick} />
      {:else if tab === "plan"}
        <PlanTab id={Number(id)} {items} target={view.target} onpick={pick} />
      {:else if tab === "sources"}
        <SourcesTab sources={consulted} {view} />
      {:else}
        <CallsTab id={Number(id)} {calls} {view} />
      {/if}
    </div>
  {:else}
    <div class="content"><EmptyState title={t("empty")} message={t("empty_hint")} /></div>
  {/if}
{/snippet}

{#if phone.current}
  <dialog
    {@attach giveBack}
    {@attach show}
    aria-label={t("panel")}
    data-conversation={id}
    oncancel={(e) => {
      if (e.target !== e.currentTarget) return;
      e.preventDefault();
      close();
    }}
    onclick={(e) => e.target === e.currentTarget && close()}
  >
    <div class="sheet">
      <span class="handle" aria-hidden="true"></span>
      {@render inside()}
    </div>
  </dialog>
{:else}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <aside {@attach giveBack} aria-label={t("panel")} data-conversation={id} onkeydown={escape}>
    {@render inside()}
  </aside>
{/if}

<style>
  aside,
  .sheet {
    display: flex;
    flex-direction: column;
    min-height: 0;
    overflow: hidden;
    background: var(--canvas);
    color: var(--text-1);
  }
  aside {
    flex-shrink: 0;
    width: 420px;
    border-left: 1px solid var(--border);
  }
  @media (max-width: 1200px) {
    aside {
      width: 360px;
    }
  }
  /* No room for two columns: over the thread, its bar and its prompt. */
  @media (max-width: 1023px) {
    aside {
      position: absolute;
      inset: 0 0 0 auto;
      z-index: 3;
      width: min(420px, 100%);
      box-shadow: var(--float-shadow);
    }
  }
  dialog {
    inset: auto 0 0;
    width: 100%;
    max-width: none;
    height: 74dvh;
    max-height: none;
    margin: 0;
    padding: 0;
    overflow: hidden;
    border: 0;
    border-top: 1px solid var(--border);
    border-radius: var(--radius-xl) var(--radius-xl) 0 0;
    background: var(--canvas);
    box-shadow: var(--float-shadow);
    animation: rise var(--dur-panel) ease-out;
  }
  dialog::backdrop {
    background: var(--overlay);
  }
  @keyframes rise {
    from {
      transform: translateY(24px);
      opacity: 0;
    }
  }
  .sheet {
    height: 100%;
    padding-bottom: env(safe-area-inset-bottom, 0px);
  }
  .handle {
    flex-shrink: 0;
    width: 36px;
    height: 4px;
    margin: var(--space-2) auto 0;
    border-radius: var(--radius-pill);
    background: var(--border-strong);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-shrink: 0;
    gap: var(--space-2);
    height: 48px;
    padding: 0 10px;
    border-bottom: 1px solid var(--border);
  }
  .head strong {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .tabs {
    display: flex;
    align-items: center;
    gap: var(--space-hair);
    min-width: 0;
    height: 100%;
    overflow-x: auto;
    overscroll-behavior: contain;
    scrollbar-width: none;
  }
  .tabs button {
    display: inline-flex;
    align-items: center;
    flex-shrink: 0;
    gap: 5px;
    height: 30px;
    padding: 0 9px;
    border: 1px solid transparent;
    border-radius: var(--radius-tab);
    background: none;
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
  }
  .tabs button:focus-visible {
    outline-offset: -2px;
  }
  .tabs button[aria-selected="true"] {
    border-color: var(--border);
    background: var(--surface);
    color: var(--text-1);
  }
  @media (hover: hover) and (pointer: fine) {
    .tabs button:hover {
      color: var(--text-1);
    }
  }
  @media (max-width: 799px) {
    .tabs button {
      height: var(--touch);
    }
  }
  .n {
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  /* It scrolls alone: the thread behind does not follow. */
  .content {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
  }
  .content:focus-visible {
    outline-offset: -2px;
  }
</style>
