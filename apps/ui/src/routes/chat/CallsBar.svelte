<script lang="ts">
  import { untrack } from "svelte";
  import type { Item } from "../../lib/stores/transcript";
  import { prefs } from "../../lib/stores/prefs.svelte";
  import { copyOf } from "../../lib/stores/transcript";
  import { Avatar, BotFrame, Button, Icon } from "../../lib/ui";
  import { activeCalls, barOf, barText, ended, lastAction, type Call } from "./calls";
  import CallsPopup from "./CallsPopup.svelte";
  import { t } from "./messages";
  import { botLabel } from "./tools";

  /** The delay a call that ends stays in the bar, under "Done". */
  const LINGER = 1500;

  /**
   * The bar above the prompt, only while a call to another bot is under way:
   * one line, whatever the number of calls. It opens a card with the details.
   */
  let { items }: { items: Item[] } = $props();

  const active = $derived(activeCalls(items));
  let finished = $state.raw<Call[]>([]);
  let previous: Call[] = [];
  const timers = new Set<ReturnType<typeof setTimeout>>();

  $effect(() => {
    const now = active;
    const gone = ended(previous, now);
    previous = now;
    // With reduced motion the bar leaves at once: nothing to wait for.
    if (!gone.length || prefs.noMotion) return;
    untrack(() => {
      finished = [...finished, ...gone];
      const timer = setTimeout(() => {
        timers.delete(timer);
        finished = finished.filter((c) => !gone.includes(c));
      }, LINGER);
      timers.add(timer);
    });
  });
  $effect(() => () => timers.forEach(clearTimeout));

  const bar = $derived(barOf(active, finished));
  let open = $state(false);
  let start = $state<string | undefined>();

  // Nothing left to show: the card goes with the bar.
  $effect(() => {
    if (!bar) untrack(() => (open = false));
  });

  function toggle() {
    start = undefined;
    open = !open;
  }
  function see(key: string) {
    start = key;
    open = true;
  }
</script>

{#if bar}
  <div class="calls">
    <div class="bar" class:waiting={bar.kind === "waiting"} role="status" aria-label={t("calls_stack")}>
      {#if bar.kind === "done"}
        <span class="main static">
          <Icon name="check" size={16} />
          <span class="text">{barText(bar)}</span>
        </span>
      {:else}
        <button
          type="button"
          class="main"
          data-popup-key
          aria-haspopup="dialog"
          aria-expanded={open}
          onclick={toggle}
        >
          {#if bar.kind === "waiting"}<span class="dot" aria-hidden="true"></span>{/if}
          {#if bar.kind === "one"}
            <BotFrame size="xs">
              <Avatar bot={copyOf(bar.lead.bot)?.bot ?? bar.lead.bot} size={14} />
            </BotFrame>
            <strong>{botLabel(bar.lead.bot)}</strong>
          {:else}
            <span class="stack" aria-hidden="true">
              {#each bar.stack as call (call.key)}
                <BotFrame size="xs">
                  <Avatar bot={copyOf(call.bot)?.bot ?? call.bot} size={14} />
                </BotFrame>
              {/each}
            </span>
            <strong class:warn={bar.kind === "waiting"}>{barText(bar)}</strong>
          {/if}
          <span class="text last">{lastAction(bar.lead.turn)}</span>
        </button>
        {#if bar.kind === "waiting"}
          <Button small data-popup-key onclick={() => see(bar.lead.key)}>{t("calls_see")}</Button>
        {/if}
      {/if}
    </div>
    {#if open && bar.kind !== "done"}
      <CallsPopup {items} calls={active} {start} onclose={() => (open = false)} />
    {/if}
  </div>
{/if}

<style>
  .calls {
    position: relative;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    min-height: var(--bar-height);
    padding: 0 var(--space-2) 0 var(--space-3);
    /* An outline, not a border: the button inside keeps the whole height to tap. */
    outline: 1px solid var(--border);
    outline-offset: -1px;
    border-radius: var(--radius-md);
    background: var(--surface-2);
    box-shadow: var(--float-shadow);
    font-size: var(--text-sm);
  }
  /* The same fine border: only the dot and the words tell it waits. */
  .main {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    min-height: var(--bar-height);
    padding: 0;
    border: 0;
    background: none;
    color: var(--text-2);
    font: inherit;
    text-align: left;
  }
  button.main {
    cursor: pointer;
  }
  .static {
    color: var(--accent-text);
  }
  strong {
    flex-shrink: 0;
    color: var(--text-1);
    font-weight: 600;
  }
  .warn {
    color: var(--accent-warn);
  }
  .dot {
    flex-shrink: 0;
    width: var(--space-2);
    height: var(--space-2);
    border-radius: var(--radius-pill);
    background: var(--accent-warn);
  }
  .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .last {
    flex: 1;
  }
  .stack {
    display: inline-flex;
    flex-shrink: 0;
  }
  .stack > :global(* + *) {
    margin-left: calc(-1 * var(--space-1));
  }
</style>
