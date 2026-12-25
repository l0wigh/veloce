<script lang="ts">
  import { untrack } from "svelte";
  import { bots, ui } from "../../lib/stores";
  import { copyOf, type ToolBlock } from "../../lib/stores/transcript";
  import { Avatar, Button, CopyButton, Icon, ScrollX } from "../../lib/ui";
  import { router } from "../../lib/router/router.svelte";
  import { parts } from "../permissions/input";
  import { keyOf } from "../permissions/queue";
  import ToolInput from "../permissions/ToolInput.svelte";
  import { visible } from "../permissions/visible";
  import Cartouche from "./Cartouche.svelte";
  import { t } from "./messages";
  import { sideLink } from "./sideLink";
  import { baseName, cleanText, lookOf } from "./toolkit";
  import { describe, status, title, type ToolStatus } from "./tools";

  /**
   * `delegated`: the call is shown by the exchange that follows it, so only
   * the key that opens its waiting request is kept; the exchange also holds
   * the ticket and "In background" of a call that does not wait.
   */
  let {
    block,
    running,
    delegated = false,
  }: { block: ToolBlock; running: boolean; delegated?: boolean } = $props();

  let open = $state(false);
  const described = $derived(describe(block.name, block.args));
  const side = sideLink();
  /** A file the call changed: the side view has its changes. */
  const changedPath = $derived(
    block.changed
      ? (block.changed.files[0]?.path ?? "")
      : (described.tool === "write" || described.tool === "edit") && block.result?.isError === false
        ? described.target
        : "",
  );
  const progress = $derived(status(block, running));
  /** The request of this call, in the conversation on screen (`/c/<id>`). */
  const review = () =>
    ui.review(keyOf({ conversation: Number(router.path.split("/")[2]), callId: block.callId }));
  /** The judge's verdict as a pixel mark: sure, unsure, unsure and then refused. */
  function checkMark(allowed: boolean, progress: string) {
    if (allowed) return { name: "check", label: "checked_ok" } as const;
    if (progress === "refused") return { name: "cross", label: "checked_refused" } as const;
    return { name: "question", label: "checked_no" } as const;
  }
  const look = $derived(lookOf(baseName(block.name)));
  const STATES = {
    running: "running",
    background: "running",
    waiting: "idle",
    done: "done",
    failed: "error",
    refused: "denied",
    stopped: "idle",
  } as const satisfies Record<ToolStatus, string>;
  /** The consulted bot, drawn in the mini-screen when it still exists. */
  const bot = $derived.by(() => {
    if (described.tool !== "ask" || !described.bot) return null;
    const name = copyOf(described.bot)?.bot ?? described.bot;
    return bots.names.includes(name) ? name : null;
  });
  /**
   * Celebrated only when seen live: the call had no result yet and the turn
   * was running when it appeared. Never after a reload nor in an old history.
   */
  const liveAtMount = untrack(() => !block.result && !block.background?.answer && running);
  const celebrate = $derived(look.celebrate && liveAtMount && progress === "done");
  /** What a key can copy: the new text of a file, or the command; with the lines added and removed. */
  const copyable = $derived.by(() => {
    const found = parts(block.name, block.args);
    const diff = found.find((p) => p.kind === "diff");
    if (diff) {
      const kept = diff.lines.filter((l) => l.sign !== "-").map((l) => l.text);
      const added = diff.lines.filter((l) => l.sign === "+").length;
      const removed = diff.lines.filter((l) => l.sign === "-").length;
      return { text: kept.join("\n"), counts: `+${added} \u2212${removed}` };
    }
    const command = found.find((p) => p.kind === "text" && p.label === "command");
    return command?.kind === "text" ? { text: command.text, counts: "" } : null;
  });
  // The result of a background ask is its ticket, written for the model.
  const result = $derived(
    !block.background ? block.result : progress === "stopped" ? undefined : block.background.answer,
  );
</script>

{#if !delegated}
<Cartouche
  family={look.family}
  variant={look.variant}
  label={title(described)}
  summary={visible(cleanText(described.target))}
  state={STATES[progress]}
  {celebrate}
  bind:open
>
  {#snippet lcd()}
    {#if bot}
      <Avatar {bot} size={12} />
    {:else}
      <Icon name={look.icon} />
    {/if}
  {/snippet}
  {#snippet aside()}
    {#if block.background}<span class="ticket mono">#{block.background.ticket}</span>{/if}
    {#if block.judged}
      {@const mark = checkMark(block.judged.allowed, progress)}
      <span class="note {mark.name}" role="img" aria-label={t(mark.label)} title={t(mark.label)}>
        <Icon name={mark.name} />
      </span>
    {/if}
    {#if progress === "waiting" || progress === "background" || progress === "stopped"}
      <span class="status {progress}">{t(`status_${progress}`)}</span>
    {/if}
  {/snippet}
  <!-- Built only when opened: results can be large. -->
  <div class="details">
    {#if block.judged}
      <p class="muted">{t("checker_said", { reason: visible(block.judged.reason) })}</p>
    {/if}
    {#if copyable}
      <div class="head">
        <span class="mono counts">{copyable.counts}</span>
        <CopyButton text={copyable.text} />
      </div>
    {/if}
    {#if changedPath && side}
      <div><Button small onclick={() => side("code", changedPath)}><Icon name="panel" />{t("side_open")}</Button></div>
    {/if}
    <ScrollX><ToolInput name={block.name} args={block.args} /></ScrollX>
    {#if result}
      <div>
        <div class="label">{t(block.background && described.tool === "ask" ? "answer" : "result")}</div>
        <ScrollX>
          <pre class:error={result.isError}>{visible(result.content) || t("no_output")}</pre>
        </ScrollX>
      </div>
    {/if}
  </div>
</Cartouche>
{/if}
{#if progress === "waiting"}
  <div>
    <Button small variant="primary" onclick={review}>
      {t("review")}
    </Button>
  </div>
{/if}

<style>
  .ticket {
    color: var(--text-2);
  }
  .note {
    display: flex;
    flex-shrink: 0;
  }
  .note.check {
    color: var(--accent-text);
  }
  .note.question {
    color: var(--accent-warn);
  }
  .note.cross {
    color: var(--danger);
  }
  .status {
    color: var(--text-3);
    white-space: nowrap;
  }
  /* A request for consent: the only amber line. */
  .status.waiting {
    color: var(--accent-warn);
    font-weight: 600;
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-1) 0;
    color: var(--text-1);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-2);
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .label {
    margin-bottom: var(--space-1);
    color: var(--text-2);
    font-size: var(--text-xs);
    font-weight: 600;
  }
  pre {
    max-height: 320px;
    margin: 0;
    padding: 7px 9px;
    overflow-y: auto;
    border-radius: var(--radius-sm);
    background: var(--recessed);
    color: var(--text-2);
    font-family: var(--font-mono);
    font-size: var(--text-code);
    line-height: 1.5;
    /* A log keeps its lines: the box scrolls sideways. */
    white-space: pre;
    width: max-content;
    min-width: 100%;
  }
  .error {
    color: var(--danger);
  }
</style>
