<script lang="ts">
  import { untrack } from "svelte";
  import type { Item } from "../../lib/stores/transcript";
  import { prefs } from "../../lib/stores/prefs.svelte";
  import { copyOf } from "../../lib/stores/transcript";
  import { Avatar, Button, Icon } from "../../lib/ui";
  import { activeCalls, approvals, barOf, barText, ended, lastAction, running, type Call } from "./calls";
  import BarFrame from "./BarFrame.svelte";
  import CallsPopup from "./CallsPopup.svelte";
  import { floating } from "./floating.svelte";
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

  // One floating card at a time: the prompt's takes the place of this one.
  $effect(() => {
    const shown = floating.open === "calls";
    untrack(() => {
      if (!shown) open = false;
    });
  });
  const show = (value: boolean) => {
    open = value;
    if (value) floating.open = "calls";
    else if (floating.open === "calls") floating.open = null;
  };
  function toggle() {
    start = undefined;
    show(!open);
  }
  function see(key: string) {
    start = key;
    show(true);
  }
</script>

{#if bar}
  <BarFrame {open} role="region" aria-label={t("calls_stack")}>
    {#snippet panel()}
      {#if open && bar.kind !== "done"}
        <CallsPopup {items} calls={active} {start} onclose={() => show(false)} />
      {/if}
    {/snippet}
    <div class="line" role="status">
      {#if bar.kind === "done"}
        <span class="main static">
          <Icon name="check" size={14} />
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
          {#if bar.kind === "one"}
            <span class="mini solo">
              <Avatar bot={copyOf(bar.lead.bot)?.bot ?? bar.lead.bot} size={12} />
            </span>
            <span class="label">{botLabel(bar.lead.bot, bar.lead.thread)}</span>
          {:else}
            <span class="avatars" aria-hidden="true">
              {#each bar.stack as call (call.key)}
                <span class="mini">
                  <Avatar bot={copyOf(call.bot)?.bot ?? call.bot} size={12} />
                </span>
              {/each}
            </span>
            {#if bar.kind === "waiting"}<span class="dot" aria-hidden="true"></span>{/if}
            <span class="label">{#if bar.kind === "waiting"}<span class="warn">{approvals(bar)}</span>{#if bar.total > bar.approvals}{" · "}{running(bar)}{/if}{:else}{barText(bar)}{/if}</span>
          {/if}
          <span class="sep" aria-hidden="true">·</span>
          <span class="text">{bar.kind === "many" ? `${botLabel(bar.lead.bot, bar.lead.thread)} · ` : ""}{lastAction(bar.lead.turn)}</span>
          {#if bar.kind !== "waiting"}<span class="up" class:open aria-hidden="true"><Icon name="down" /></span>{/if}
        </button>
        {#if bar.kind === "waiting"}
          <Button small data-popup-key onclick={() => see(bar.lead.key)}>{t("calls_see")}</Button>
        {/if}
      {/if}
    </div>
  </BarFrame>
{/if}

<style>
  .main {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--space-2);
    min-width: 0;
    height: 100%;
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
  .label {
    flex-shrink: 0;
    color: var(--text-1);
    font-weight: 600;
    white-space: nowrap;
  }
  .warn {
    color: var(--accent-warn);
    font-weight: 600;
  }
  .sep {
    flex-shrink: 0;
    color: var(--text-3);
  }
  .dot {
    flex-shrink: 0;
    width: var(--pill-dot);
    height: var(--pill-dot);
    border-radius: var(--radius-pill);
    background: var(--accent-warn);
  }
  .text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* The panel opens above the line: folded, the arrow points up; open, down. */
  .up {
    display: flex;
    flex-shrink: 0;
    color: var(--text-2);
    transform: rotate(180deg);
    transition: transform var(--dur-fast) ease;
  }
  .up.open {
    transform: none;
  }
  /* The chips sit side by side: overlapping frames looked like a rendering bug. */
  .avatars {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    flex-shrink: 0;
  }
  .mini {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    width: var(--mini-chip);
    height: var(--mini-chip);
    border: 1px solid var(--line-strong);
    border-radius: 5px;
    background: var(--card);
  }
</style>
