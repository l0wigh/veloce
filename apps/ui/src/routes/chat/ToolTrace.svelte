<script lang="ts">
  import { ui } from "../../lib/stores";
  import type { ToolBlock } from "../../lib/stores/transcript";
  import { Button, CopyButton, PixelIcon, ScrollX, Spinner } from "../../lib/ui";
  import { parts } from "../permissions/input";
  import ToolInput from "../permissions/ToolInput.svelte";
  import { visible } from "../permissions/visible";
  import Disclosure from "./Disclosure.svelte";
  import { t } from "./messages";
  import { describe, status, title } from "./tools";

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
  const progress = $derived(status(block, running));
  /** The judge's verdict as a pixel mark: sure, unsure, unsure and then refused. */
  function checkMark(allowed: boolean, progress: string) {
    if (allowed) return { name: "check", label: "checked_ok" } as const;
    if (progress === "refused") return { name: "cross", label: "checked_refused" } as const;
    return { name: "question", label: "checked_no" } as const;
  }
  const alert = $derived(progress === "failed" || progress === "refused");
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
<Disclosure bind:open {alert} plain>
  {#snippet summary()}
    {#if progress === "running" || progress === "background"}
      <span class="state"><Spinner size={13} /></span>
    {/if}
    <strong class="title">{title(described)}</strong>
    {#if described.target}<span class="target mono">{visible(described.target)}</span>{/if}
  {/snippet}
  {#snippet aside()}
    {#if block.background}<span class="ticket mono">#{block.background.ticket}</span>{/if}
    {#if block.judged}
      {@const mark = checkMark(block.judged.allowed, progress)}
      <span class="note {mark.name}" role="img" aria-label={t(mark.label)} title={t(mark.label)}>
        <PixelIcon name={mark.name} />
      </span>
    {/if}
    <span class="pill {progress}">{t(`status_${progress}`)}</span>
  {/snippet}
  <!-- Built only when asked for: results can be large. -->
  {#if open}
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
      <ScrollX><ToolInput name={block.name} args={block.args} /></ScrollX>
      {#if result}
        <div>
          <div class="label">{t(block.background && block.name === "ask" ? "answer" : "result")}</div>
          <ScrollX>
            <pre class:error={result.isError}>{visible(result.content) || t("no_output")}</pre>
          </ScrollX>
        </div>
      {/if}
    </div>
  {/if}
</Disclosure>
{/if}
{#if progress === "waiting"}
  <div>
    <Button small variant="primary" onclick={() => (ui.permissionsOpen = true)}>
      {t("review")}
    </Button>
  </div>
{/if}

<style>
  .state {
    display: flex;
    flex-shrink: 0;
  }
  .title {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: var(--text-1);
    font-weight: 600;
  }
  .target {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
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
  /* The mock-up's .pill: 6px radius, a soft tone. */
  .pill {
    padding: 2px 7px;
    border: 1px solid var(--line);
    border-radius: var(--radius-xs);
    background: var(--card);
    color: var(--text-2);
    font-size: var(--text-2xs);
    font-weight: 600;
    white-space: nowrap;
  }
  .pill.done {
    border-color: transparent;
    background: var(--accent-soft);
    color: var(--accent-text);
  }
  .pill.running,
  .pill.background {
    color: var(--accent-text);
  }
  .pill.waiting {
    border-color: transparent;
    background: var(--accent-warn-soft);
    color: var(--accent-warn);
  }
  .pill.failed,
  .pill.refused {
    border-color: transparent;
    background: var(--danger-soft);
    color: var(--danger);
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-2) 10px;
    border-top: 0;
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
