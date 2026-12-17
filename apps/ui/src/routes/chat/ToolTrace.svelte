<script lang="ts">
  import { ui } from "../../lib/stores";
  import type { ToolBlock } from "../../lib/stores/transcript";
  import { Button, Icon, ScrollX, Spinner } from "../../lib/ui";
  import type { IconName } from "../../lib/ui/Icon.svelte";
  import ToolInput from "../permissions/ToolInput.svelte";
  import { visible } from "../permissions/visible";
  import Disclosure from "./Disclosure.svelte";
  import { t } from "./messages";
  import { describe, status, title } from "./tools";

  let { block, running }: { block: ToolBlock; running: boolean } = $props();

  let open = $state(false);
  const described = $derived(describe(block.name, block.args));
  const progress = $derived(status(block, running));
  const icons: Record<typeof progress, IconName> = {
    running: "chevron", // the spinner takes its place
    background: "chevron",
    waiting: "bell",
    done: "check",
    failed: "close",
    refused: "close",
    stopped: "stop",
  };
  const alert = $derived(progress === "failed" || progress === "refused");
  // The result of a background ask is its ticket, written for the model.
  const result = $derived(
    !block.background ? block.result : progress === "stopped" ? undefined : block.background.answer,
  );
</script>

<Disclosure bind:open {alert}>
  {#snippet summary()}
    <span class="state {progress}">
      {#if progress === "running" || progress === "background"}
        <Spinner size={14} />
      {:else}
        <Icon name={icons[progress]} size={14} />
      {/if}
    </span>
    <span class="what">
      <span class="title">{title(described)}</span>
      {#if described.target}<span class="target mono">{visible(described.target)}</span>{/if}
    </span>
    <span class="badges">
      {#if block.background}<span class="ticket mono">#{block.background.ticket}</span>{/if}
      {#if block.judged}
        <span class="badge {block.judged.allowed ? 'done' : 'unsure'}">
          {t(block.judged.allowed ? "checked_ok" : "checked_no")}
        </span>
      {/if}
      <span class="badge {progress}">{t(`status_${progress}`)}</span>
    </span>
  {/snippet}
  <!-- Built only when asked for: results can be large. -->
  {#if open}
    <div class="details">
      {#if block.judged}
        <p class="muted">{t("checker_said", { reason: visible(block.judged.reason) })}</p>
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
  .what {
    flex: 1 1 auto;
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    min-width: 0;
  }
  .title,
  .target {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
  /* The target gives way first. */
  .title {
    flex-shrink: 0;
    max-width: 100%;
  }
  .target {
    min-width: 0;
    font-size: var(--text-xs);
  }
  .badges {
    display: flex;
    flex-shrink: 0;
    gap: var(--space-2);
    font-size: var(--text-xs);
    line-height: 1.4;
    white-space: nowrap;
  }
  .done {
    color: var(--accent-text);
  }
  .running,
  .background,
  .waiting {
    color: var(--accent);
  }
  .ticket {
    color: var(--text-2);
  }
  .unsure {
    color: var(--info);
  }
  .failed,
  .refused {
    color: var(--danger);
  }
  .badge.failed,
  .badge.refused {
    padding: 0 var(--space-2);
    border-radius: var(--radius-pill);
    background: var(--danger-soft);
    font-weight: 600;
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding-top: var(--space-2);
    color: var(--text-1);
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
    padding: var(--space-3);
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--recessed);
    font-family: var(--font-mono);
    font-size: var(--text-sm);
    /* A log keeps its lines: the box scrolls sideways. */
    white-space: pre;
    width: max-content;
    min-width: 100%;
  }
  .error {
    color: var(--danger);
  }
</style>
