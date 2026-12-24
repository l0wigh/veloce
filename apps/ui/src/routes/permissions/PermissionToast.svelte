<script lang="ts">
  // A waiting request, in short. It stays until answered or put away, never
  // takes the focus, and answers nothing: that is for the window.
  import { Avatar, BotFrame, Button, PixelIcon } from "../../lib/ui";
  import { copyOf } from "../../lib/stores/transcript";
  import type { Pending } from "../../lib/stores";
  import { botLabel, describe, title } from "../chat/tools";
  import { t } from "./messages";
  import { remaining } from "./queue";
  import { visible } from "./visible";

  let {
    request,
    more,
    onlook,
    onclose,
  }: {
    request: Pending;
    /** How many others wait. */
    more: number;
    onlook: () => void;
    onclose: () => void;
  } = $props();

  let now = $state(Date.now());
  $effect(() => {
    const tick = setInterval(() => (now = Date.now()), 1000);
    return () => clearInterval(tick);
  });

  const bot = $derived(copyOf(request.bot)?.bot ?? request.bot);
  const described = $derived(describe(request.name, request.args));
  // Without its arguments, the summary ("<tool> <what it touches>") still says it.
  const target = $derived(
    described.target ||
      (request.summary.startsWith(`${request.name} `)
        ? request.summary.slice(request.name.length + 1)
        : ""),
  );
</script>

<div class="toast" role="group" aria-label={t("title")}>
  <BotFrame {bot}><Avatar {bot} state="permission" size={24} /></BotFrame>
  <div class="text">
    <div class="line">
      <strong>{t("wants", { bot: botLabel(request.bot) })}</strong>
      {#if request.expiresAt}<span class="time">{remaining(request.expiresAt, now)}</span>{/if}
      {#if more > 0}
        <span class="more" title={t(more === 1 ? "more_one" : "more_other", { n: more })}>+{more}</span>
      {/if}
    </div>
    <div class="action" aria-live="polite">
      {visible(title(described), true)}
      {#if target}<span class="target">{visible(target.slice(0, 200), true)}</span>{/if}
    </div>
  </div>
  <Button icon aria-label={t("look")} title={t("look")} onclick={onlook}><PixelIcon name="eye" /></Button>
  <Button icon aria-label={t("put_away")} title={t("put_away")} onclick={onclose}><PixelIcon name="close" /></Button>
</div>

<style>
  .toast {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    width: 100%;
    padding: var(--space-2) var(--space-3);
    border: 1px solid color-mix(in srgb, var(--accent-warn) 35%, transparent);
    border-radius: 12px;
    /* The island's surface, tinted amber. */
    background:
      linear-gradient(var(--accent-warn-soft), var(--accent-warn-soft)),
      var(--island-bg);
    box-shadow: var(--island-shadow);
    pointer-events: auto;
  }
  .text {
    flex: 1;
    min-width: 0;
    font-size: var(--text-sm);
    line-height: 1.35;
  }
  .line {
    display: flex;
    gap: var(--space-2);
  }
  strong,
  .action {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  .time {
    color: var(--text-2);
    font-variant-numeric: tabular-nums;
  }
  .more {
    color: var(--accent-warn);
    font-weight: 600;
  }
  .target {
    color: var(--text-2);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
  }
</style>
