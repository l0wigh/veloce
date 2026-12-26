<script lang="ts">
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import type { Pending } from "../../lib/stores/chats.svelte";
  import { copyOf } from "../../lib/stores/transcript";
  import { keyOf } from "../permissions/queue";
  import { why } from "../permissions/reasons";
  import ToolInput from "../permissions/ToolInput.svelte";
  import { visible } from "../permissions/visible";
  import { botLabel } from "./tools";
  import { t } from "./voiceMessages";

  // A permission asked during a call. It never takes the focus: a key pressed
  // for something else must not accept.
  let {
    request,
    more,
    onanswer,
    onlook,
  }: {
    request: Pending;
    /** How many others wait. */
    more: number;
    onanswer: (allow: boolean) => void;
    /** Shows the request in the thread. */
    onlook: () => void;
  } = $props();

  const key = $derived(keyOf(request));
  const args = $derived(request.args);
  /** Nothing to read: it can only be allowed from the full window. */
  const unknown = $derived(
    args === null ||
      args === undefined ||
      args === "" ||
      (typeof args === "object" && Object.keys(args).length === 0),
  );

  /** The request whose end has been on screen. */
  let read = $state<string>();
  const watchEnd = (of: string) => (box: HTMLElement) => {
    const check = () => {
      // Not displayed: nothing has been seen.
      if (box.checkVisibility && !box.checkVisibility()) return;
      if (box.scrollTop + box.clientHeight >= box.scrollHeight - 4) read = of;
    };
    check();
    box.addEventListener("scroll", check, { passive: true });
    const observer = typeof ResizeObserver === "function" ? new ResizeObserver(check) : null;
    observer?.observe(box);
    for (const child of box.children) observer?.observe(child);
    return () => {
      observer?.disconnect();
      box.removeEventListener("scroll", check);
    };
  };
</script>

<div class="dock" role="group" aria-label={t("approval")}>
  <!-- New elements for a new request: a click begun on the old one is lost. -->
  {#key key}
    <div class="head">
      <div class="who">
        <Avatar bot={copyOf(request.bot)?.bot ?? request.bot} size={24} />
        <strong>{t("wants", { bot: botLabel(request.bot), tool: visible(request.name, true) })}</strong>
      </div>
      <span class="tag">{t("required")}</span>
    </div>
    <div class="request" {@attach watchEnd(key)}>
      <div class="stack">
        <ToolInput name={request.name} {args} />
        {#if request.reason}<p>{why(request.reason)}</p>{/if}
      </div>
    </div>
    <p role="status">
      {unknown ? t("no_content") : read !== key ? t("read_all") : t("approval_help")}
      {#if more > 0}<span>{t("more", { n: more })}</span>{/if}
    </p>
    <div class="actions">
      <button type="button" onclick={onlook}>{t("look")}</button>
      <button type="button" class="deny" onclick={() => onanswer(false)}>{t("deny")}</button>
      <button type="button" class="allow" disabled={unknown || read !== key} onclick={() => onanswer(true)}>
        {t("allow")}
      </button>
    </div>
  {/key}
</div>

<style>
  .dock {
    display: flex;
    flex-direction: column;
    gap: 10px;
    width: 100%;
    min-width: 0;
    padding: 12px 14px;
    border: 1.5px solid var(--accent-warn);
    border-radius: var(--radius-md);
    background: var(--surface);
  }
  .head,
  .who,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2);
  }
  .head {
    justify-content: space-between;
  }
  .actions {
    justify-content: flex-end;
  }
  .who {
    flex-wrap: nowrap;
    min-width: 0;
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  /* All that is to be read, and the only part that scrolls. */
  .request {
    max-height: min(30dvh, 240px);
    overflow-y: auto;
  }
  .tag {
    padding: 2px 8px;
    border: 1px solid var(--warn-border);
    border-radius: var(--radius-sm);
    background: var(--accent-warn-soft);
    color: var(--warn-text);
    font-size: var(--text-2xs);
    font-weight: 500;
  }
  p {
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  button {
    min-height: var(--touch);
    padding: 0 13px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-sm);
    background: var(--canvas);
    color: var(--text-1);
    font-size: var(--text-sm);
    font-weight: 500;
    cursor: pointer;
  }
  button:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
  .deny {
    border-color: var(--danger-border);
    background: var(--danger-soft);
    color: var(--danger-text);
  }
  .allow {
    border-color: var(--accent-fill);
    background: var(--accent-fill);
    color: var(--on-accent);
  }
  @media (max-width: 640px) {
    button {
      min-height: 44px;
    }
  }
</style>
