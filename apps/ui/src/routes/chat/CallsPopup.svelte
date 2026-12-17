<script lang="ts">
  import type { Item } from "../../lib/stores/transcript";
  import { Button, Icon } from "../../lib/ui";
  import { delegatedTurns, type Call } from "./calls";
  import CallsList from "./CallsList.svelte";
  import { t } from "./messages";
  import PopupMenu from "./PopupMenu.svelte";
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
  const shown = $derived(key ? delegatedTurns(items).find((turn) => turn.key === key) : undefined);
</script>

<PopupMenu label={t("calls_title")} {onclose} wide>
  <div class="head">
    {#if shown && calls.length > 1}
      <Button
        square
        small
        variant="ghost"
        aria-label={t("calls_back")}
        title={t("calls_back")}
        onclick={() => (chosen = null)}
      >
        <Icon name="back" size={16} />
      </Button>
    {/if}
    <strong>{shown ? botLabel(shown.bot) : t("calls_title")}</strong>
    <span class="gap"></span>
    <Button
      square
      small
      variant="ghost"
      aria-label={t("calls_close")}
      title={t("calls_close")}
      onclick={onclose}
    >
      <Icon name="close" size={16} />
    </Button>
  </div>
  <div class="body">
    {#if shown}
      <TurnView turn={shown} nested whole />
    {:else}
      <CallsList {calls} onopen={(call) => (chosen = call.key)} />
    {/if}
  </div>
</PopupMenu>

<style>
  .head {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-2) var(--space-1) var(--space-3);
    border-bottom: 1px solid var(--border);
    font-size: var(--text-sm);
  }
  .gap {
    flex: 1;
  }
  .body {
    min-height: 0;
    padding: var(--space-3);
    overflow-y: auto;
    overscroll-behavior: contain;
  }
</style>
