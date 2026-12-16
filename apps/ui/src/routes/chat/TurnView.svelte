<script lang="ts">
  import type { AvatarState } from "../../lib/avatar/identity";
  import type { Turn } from "../../lib/stores/transcript";
  import { Avatar, Chip, Markdown, Spinner } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import { cost, tokens, truncated } from "./format";
  import { t } from "./messages";
  import ToolTrace from "./ToolTrace.svelte";
  import Self from "./TurnView.svelte";

  /** `nested`: what a consulted bot did. */
  let { turn, nested = false }: { turn: Turn; nested?: boolean } = $props();

  const running = $derived(turn.status === "running");
  const waiting = $derived(turn.blocks.some((b) => b.kind === "tool" && b.permission?.waiting));
  const avatar = $derived<AvatarState>(
    turn.status === "error" ? "error" : !running ? "idle" : waiting ? "permission" : "stream",
  );
  const used = $derived(turn.usage && tokens(turn.usage));
</script>

<article class:nested>
  <header>
    <Avatar bot={turn.bot} state={avatar} size={nested ? 18 : 24} />
    <strong>{nested ? t("consulted", { bot: turn.bot }) : turn.bot}</strong>
    {#if nested && running}<Chip tone="ok">{t("status_running")}</Chip>{/if}
  </header>

  <div class="blocks">
    {#each turn.blocks as block, i (i)}
      {#if block.kind === "text"}
        <Markdown source={block.text} />
      {:else if block.kind === "reasoning"}
        <details class="thinking">
          <summary>
            {#if running && i === turn.blocks.length - 1}
              <Spinner size={12} />{t("thinking_live")}
            {:else}
              {t("thinking")}
            {/if}
          </summary>
          <div class="thought"><Markdown source={block.text} /></div>
        </details>
      {:else if block.kind === "tool"}
        <ToolTrace {block} {running} />
        {#if block.delegated}<Self turn={block.delegated} nested />{/if}
      {:else if block.kind === "delegated"}
        <Self turn={block.turn} nested />
      {:else if block.kind === "learned"}
        <div><Chip tone="info">{t("learned", { summary: visible(block.summary) })}</Chip></div>
      {:else if block.kind === "compacted"}
        <p class="divider">{t("compacted", { n: block.messages })}</p>
      {:else if block.kind === "warning"}
        <p class="notice">{t("warning")} : {visible(block.message)}</p>
      {:else}
        <p class="notice error" role="alert">
          <strong>{t("failed_turn")}</strong><br />{visible(block.message)}
        </p>
      {/if}
    {/each}
    {#if running && turn.blocks.length === 0}
      <p class="muted row"><Spinner size={12} />{t("thinking_wait", { bot: turn.bot })}</p>
    {/if}
  </div>

  {#if turn.status === "cancelled"}
    <div><Chip>{t("stopped")}</Chip></div>
  {/if}
  {#if truncated(turn.stopReason)}<p class="notice">{t("cut_off")}</p>{/if}
  {#if used}
    <footer class="muted">
      <span>{t("tokens", used)}</span>
      {#if turn.costUsd !== undefined}
        <span>{t(turn.costPartial ? "cost_partial" : "cost", { cost: cost(turn.costUsd) })}</span>
      {/if}
    </footer>
  {/if}
</article>

<style>
  article {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-2);
    min-width: 0;
  }
  /* Narrow indent: consulted bots can consult others, on a phone too. */
  .nested {
    padding-left: var(--v-space-2);
    border-left: 2px solid var(--v-ok);
  }
  header,
  footer {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--v-space-2);
  }
  footer {
    column-gap: var(--v-space-4);
    font-size: var(--v-text-xs);
  }
  .blocks {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-3);
    min-width: 0;
  }
  .thinking summary {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
    min-height: var(--v-touch);
    cursor: pointer;
    color: var(--v-muted);
    font-size: var(--v-text-sm);
  }
  /* A flex summary has no marker of its own: without one it reads as text. */
  .thinking summary::after {
    content: "›";
  }
  .thinking[open] summary::after {
    transform: rotate(90deg);
  }
  .thought {
    padding-left: var(--v-space-3);
    border-left: 2px solid var(--v-border-strong);
    color: var(--v-muted);
  }
  .divider {
    color: var(--v-subtle);
    font-size: var(--v-text-xs);
    text-align: center;
  }
  .notice {
    padding: var(--v-space-3);
    border-radius: var(--v-radius-sm);
    background: var(--v-accent-soft);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .error {
    background: var(--v-danger-soft);
    color: var(--v-danger);
  }
</style>
