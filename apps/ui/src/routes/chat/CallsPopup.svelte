<script lang="ts">
  import type { Item } from "../../lib/stores/transcript";
  import { Avatar, Button, Icon } from "../../lib/ui";
  import { copyOf } from "../../lib/stores/transcript";
  import { askedOf, delegatedTurns, type Call } from "./calls";
  import CallsList from "./CallsList.svelte";
  import { t } from "./messages";
  import TurnView from "./TurnView.svelte";
  import { botLabel } from "./tools";

  /**
   * The calls to other bots, in a card that opens upward: the list (requests
   * first), then one call in full with the same views as the thread. A request
   * is answered as everywhere: its button opens the permission window.
   */
  let {
    items,
    calls,
    start,
    onclose,
  }: {
    items: Item[];
    calls: Call[];
    /** The call to show at once; without it, the list (or the only call). */
    start?: string;
    onclose: () => void;
  } = $props();

  /** `null`: the list, asked for by the user. */
  let chosen = $state<string | null | undefined>();
  const key = $derived(
    chosen === null ? undefined : (chosen ?? start ?? (calls.length === 1 ? calls[0].key : undefined)),
  );
  // A call that just ended is no longer in `calls`, but stays readable.
  const opener = document.activeElement as HTMLElement | null;

  /** As the prompt's cards: Escape or a tap outside folds it, the focus goes back. */
  const attach = (node: HTMLElement) => {
    const outside = (e: Event) => {
      const target = e.target as Element;
      if (!target.closest?.("[data-popup-key]") && !node.parentElement?.closest(".frame")?.contains(target)) onclose();
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const active = document.activeElement;
      if (active !== document.body && !active?.closest("[data-popup-key]")) return;
      onclose();
    };
    document.addEventListener("pointerdown", outside, true);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", outside, true);
      document.removeEventListener("keydown", escape);
      const active = document.activeElement;
      if (opener?.isConnected && (active === document.body || node.contains(active))) {
        opener.focus({ preventScroll: true });
      }
    };
  };

  const shown = $derived(key ? delegatedTurns(items).find((turn) => turn.key === key) : undefined);
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="popup"
  role="dialog"
  aria-label={t("calls_title")}
  tabindex="-1"
  {@attach attach}
  onkeydown={(e) => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    onclose();
  }}
>
  <div class="head">
    {#if shown && calls.length > 1}
      <Button icon aria-label={t("calls_back")} title={t("calls_back")} onclick={() => (chosen = null)}>
        <Icon name="back" />
      </Button>
    {/if}
    {#if shown}
      <span class="mini">
        <Avatar bot={copyOf(shown.bot)?.bot ?? shown.bot} size={12} />
      </span>
    {/if}
    <strong>{shown ? botLabel(shown.bot, shown.thread) : `${t("calls_title")} (${calls.length})`}</strong>
  </div>
  <div class="body">
    {#if shown}
      <TurnView turn={shown} nested whole ask={askedOf(items, shown.key)} />
    {:else}
      <CallsList {calls} onopen={(call) => (chosen = call.key)} />
    {/if}
  </div>
</div>

<style>
  .popup {
    display: flex;
    flex-direction: column;
    max-height: var(--popup-max-height);
  }
  .popup:focus {
    outline: none;
  }
  .head {
    display: flex;
    align-items: center;
    flex-shrink: 0;
    gap: var(--space-2);
    height: 40px;
    padding: 0 var(--space-3);
    border-bottom: 1px solid var(--line);
    font-size: var(--text-ui);
  }
  .mini {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--mini-chip);
    height: var(--mini-chip);
    border: 1px solid var(--line-strong);
    border-radius: 5px;
    background: var(--card);
  }
  .body {
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
  }
  /* The detail is read on the recessed ground, as in the mock-up. */
  .body:has(:global(.rail)) {
    padding: var(--space-3);
    background: var(--recessed);
  }
</style>
