<script lang="ts">
  import { Icon } from "../../lib/ui";
  import type { CallView } from "../../lib/voice/types";
  import VoiceEmblem from "./VoiceEmblem.svelte";
  import { t } from "./voiceMessages";
  import VoiceMeters from "./VoiceMeters.svelte";

  /** The prompt while a call is on: what happens, how loud, and the commands. */
  let {
    call,
    bot,
    plan,
    keyboard,
    onkeyboard,
    input,
    output,
  }: {
    call: CallView;
    bot: string;
    plan: boolean;
    /** The written prompt is open. */
    keyboard: boolean;
    onkeyboard: () => void;
    /** Names of the engines in use: what listens, what speaks. */
    input: string;
    output: string;
  } = $props();

  const two = (n: number) => String(n).padStart(2, "0");
  const time = $derived.by(() => {
    const s = Math.floor(call.seconds);
    const h = Math.floor(s / 3600);
    const rest = `${two(Math.floor(s / 60) % 60)}:${two(s % 60)}`;
    return h ? `${h}:${rest}` : rest;
  });
  const title = $derived(t(`state_${call.state}`, { bot }));
  const sub = $derived(
    call.state === "transcribing" ? input : t(`sub_${call.state}`, { bot, engine: output }),
  );

  // "Hold to talk": the finger, the mouse or a key, whichever pressed first.
  let held = false;
  function press() {
    if (held) return;
    held = true;
    call.press();
  }
  function release() {
    if (!held) return;
    held = false;
    call.release();
  }
  function down(e: PointerEvent) {
    if (e.button) return;
    e.preventDefault();
    // The release must be heard even if the finger slides away.
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    press();
  }
  const isHoldKey = (e: KeyboardEvent) => e.key === " " || e.key === "Enter";
  function keydown(e: KeyboardEvent) {
    if (!isHoldKey(e)) return;
    e.preventDefault();
    if (!e.repeat) press();
  }
  function keyup(e: KeyboardEvent) {
    if (!isHoldKey(e)) return;
    e.preventDefault();
    release();
  }
  // The bar may leave while it is held: the microphone must not stay open.
  function bar(_: HTMLElement) {
    return { destroy: release };
  }
</script>

<div class="voice {call.state}" class:plan role="region" aria-label={t("region")} data-voice={call.state}>
  <span class="sr" role="status">{title}</span>
  <div class="top">
    <div class="state">
      <VoiceEmblem state={call.state} />
      <div class="titles">
        <div class="title">
          <span class="truncate" data-voice-title>{title}</span>
          <span class="time">{time}</span>
        </div>
        <div class="sub truncate">{sub}</div>
      </div>
    </div>
    <VoiceMeters user={call.userLevel} bot={call.botLevel} name={bot} />
  </div>

  {#if call.ptt}
    <div class="hold-wrap">
      <button
        type="button"
        class="hold {call.pttState}"
        data-ptt
        use:bar
        onpointerdown={down}
        onpointerup={release}
        onpointercancel={release}
        onlostpointercapture={release}
        onkeydown={keydown}
        onkeyup={keyup}
        onblur={release}
        oncontextmenu={(e) => e.preventDefault()}
      >
        <Icon name="mic" />
        <span>{t(call.pttState === "held" ? "held" : call.pttState === "sending" ? "sending" : "hold")}</span>
      </button>
    </div>
  {/if}

  <div class="controls">
    <div class="left">
      <button
        type="button"
        class="btn"
        class:danger={call.muted}
        aria-label={t(call.muted ? "unmute" : "mute")}
        aria-pressed={call.muted}
        title={t(call.muted ? "unmute" : "mute")}
        onclick={() => call.toggleMute()}
      >
        <Icon name={call.muted ? "mic-off" : "mic"} />
        <span class="word">{t(call.muted ? "unmute_short" : "mute_short")}</span>
      </button>
      <button
        type="button"
        class="btn"
        aria-label={t("interrupt")}
        title={t("interrupt")}
        disabled={!call.canInterrupt}
        onclick={() => call.interrupt()}
      >
        <Icon name="stop" />
        <span class="word">{t("interrupt")}</span>
      </button>
      <button
        type="button"
        class="btn"
        class:primary={call.ptt}
        aria-label={t("hold")}
        aria-pressed={call.ptt}
        title={t("hold")}
        onclick={() => call.togglePtt()}
      >
        <Icon name="hand" />
        <span class="word">{t("hold")}</span>
      </button>
      <button
        type="button"
        class="btn ghost"
        class:selected={keyboard}
        aria-label={t("keyboard")}
        aria-expanded={keyboard}
        title={t("keyboard")}
        onclick={onkeyboard}
      >
        <Icon name="keyboard" />
        <span class="word">{t("keyboard")}</span>
      </button>
    </div>
    <button type="button" class="btn leave" aria-label={t("leave")} title={t("leave")} onclick={() => call.end()}>
      <Icon name="hang-up" />
      <span class="word">{t("leave_short")}</span>
    </button>
  </div>
</div>

<style>
  .voice {
    display: flex;
    flex-direction: column;
    width: 100%;
    min-width: 0;
    border: 1.5px solid var(--accent);
    border-radius: var(--prompt-radius);
    background: var(--surface);
    /* The layout follows the room of the prompt, not of the window. */
    container-type: inline-size;
    animation: morph 160ms ease-out;
  }
  .thinking,
  .bot_speaking {
    border-color: var(--success);
  }
  .tool {
    border-color: var(--accent-warn);
  }
  .muted {
    border-color: var(--border-strong);
  }
  .plan {
    border-color: var(--plan);
  }
  .error {
    border-color: var(--danger);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: 12px 14px 10px;
  }
  .state {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 11px;
    min-width: 0;
  }
  .titles {
    flex: 1;
    min-width: 0;
  }
  .title {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    color: var(--text-1);
    font-size: var(--text-md);
    font-weight: 600;
  }
  .truncate {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .time {
    padding: 1px 7px;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    color: var(--text-2);
    font-size: var(--text-2xs);
    font-variant-numeric: tabular-nums;
    font-weight: 500;
  }
  .sub {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .hold-wrap {
    padding: 0 12px 10px;
  }
  .hold {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
    width: 100%;
    min-height: 50px;
    padding: 0 14px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--canvas);
    color: var(--text-1);
    font-weight: 600;
    cursor: pointer;
    touch-action: none;
    user-select: none;
    -webkit-user-select: none;
    -webkit-touch-callout: none;
    transition: transform var(--dur-press) ease;
  }
  .hold.held {
    border-color: var(--accent-fill);
    background: var(--accent-fill);
    color: var(--on-accent);
    transform: scale(0.985);
  }
  .hold.sending {
    border-color: var(--accent-border);
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .controls {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    margin: 0 12px;
    padding: 10px 0;
    border-top: 1px solid var(--border);
  }
  .left {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .btn {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    gap: 7px;
    min-width: var(--touch);
    min-height: var(--touch);
    padding: 0 12px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-sm);
    font-weight: 500;
    white-space: nowrap;
    cursor: pointer;
    transition: transform var(--dur-press) ease;
  }
  .btn:active:not(:disabled) {
    transform: scale(0.97);
  }
  .btn:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }
  .ghost {
    border-color: transparent;
    background: transparent;
    color: var(--text-2);
  }
  .selected {
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .primary {
    border-color: var(--accent-fill);
    background: var(--accent-fill);
    color: var(--on-accent);
  }
  .danger {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  .leave {
    border-color: var(--danger-fill);
    border-radius: var(--radius-pill);
    background: var(--danger-fill);
    color: var(--on-danger);
  }
  /* Icons alone when the words would not fit. */
  @container (max-width: 660px) {
    .word {
      display: none;
    }
    .btn {
      padding: 0;
    }
  }
  @container (max-width: 560px) {
    .top {
      flex-direction: column;
      align-items: stretch;
      gap: 10px;
    }
  }
  @media (max-width: 640px) {
    .btn {
      min-width: 44px;
      min-height: 44px;
    }
  }
  /* Five keys of 44px in 320px. */
  @container (max-width: 340px) {
    .controls {
      margin: 0 6px;
      gap: 2px;
    }
    .left {
      flex-wrap: nowrap;
      gap: 2px;
    }
  }
  @keyframes morph {
    from {
      opacity: 0.75;
      transform: translateY(4px);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .voice {
      animation: none;
    }
  }
</style>
