<script lang="ts">
  import { ui } from "../../lib/stores";
  import type { ToolBlock } from "../../lib/stores/transcript";
  import { Button, Chip, Spinner } from "../../lib/ui";
  import ToolInput from "../permissions/ToolInput.svelte";
  import { visible } from "../permissions/visible";
  import { t } from "./messages";
  import { describe, status, title } from "./tools";

  let { block, running }: { block: ToolBlock; running: boolean } = $props();

  let open = $state(false);
  const described = $derived(describe(block.name, block.args));
  const progress = $derived(status(block, running));
  const tones = {
    running: "accent",
    waiting: "accent",
    done: "ok",
    failed: "danger",
    refused: "danger",
    stopped: "neutral",
  } as const;
</script>

<details bind:open>
  <summary>
    {#if progress === "running"}<Spinner size={12} />{/if}
    <span class="what">
      <span class="title">{title(described)}</span>
      {#if described.target}<span class="target mono">{visible(described.target)}</span>{/if}
    </span>
    {#if block.judged}
      <Chip tone={block.judged.allowed ? "ok" : "info"}>
        {t(block.judged.allowed ? "checked_ok" : "checked_no")}
      </Chip>
    {/if}
    <Chip tone={tones[progress]}>{t(`status_${progress}`)}</Chip>
  </summary>
  <!-- Built only when asked for: results can be large. -->
  {#if open}
    <div class="details">
      {#if block.judged}
        <p class="muted">{t("checker_said", { reason: visible(block.judged.reason) })}</p>
      {/if}
      <ToolInput name={block.name} args={block.args} />
      {#if block.result}
        <div>
          <div class="label">{t("result")}</div>
          <pre class:error={block.result.isError}>{visible(block.result.content) ||
              t("no_output")}</pre>
        </div>
      {/if}
    </div>
  {/if}
</details>
{#if progress === "waiting"}
  <div>
    <Button small variant="primary" onclick={() => (ui.permissionsOpen = true)}>
      {t("review")}
    </Button>
  </div>
{/if}

<style>
  details {
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-sm);
    background: var(--v-glass);
  }
  summary {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--v-space-2);
    min-height: var(--v-touch);
    padding: var(--v-space-1) var(--v-space-3);
    cursor: pointer;
    font-size: var(--v-text-sm);
  }
  .what {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--v-space-2);
    min-width: 0;
  }
  .title {
    font-weight: 600;
  }
  .target {
    min-width: 0;
    max-width: 100%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    color: var(--v-muted);
  }
  .details {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-3);
    padding: var(--v-space-3);
    border-top: 1px solid var(--v-border);
  }
  .label {
    margin-bottom: var(--v-space-1);
    color: var(--v-muted);
    font-size: var(--v-text-xs);
    font-weight: 600;
  }
  pre {
    max-height: 320px;
    margin: 0;
    padding: var(--v-space-3);
    overflow-y: auto;
    border: 1px solid var(--v-border);
    border-radius: var(--v-radius-sm);
    background: var(--v-bg);
    font-family: var(--v-font-mono);
    font-size: var(--v-text-sm);
    white-space: break-spaces;
    overflow-wrap: anywhere;
  }
  .error {
    color: var(--v-danger);
  }
</style>
