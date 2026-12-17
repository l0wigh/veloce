<script lang="ts">
  import type { AvatarState } from "../../lib/avatar/identity";
  import { copyOf, type Awaited, type Turn } from "../../lib/stores/transcript";
  import { Avatar, BotFrame, Chip, Markdown, Spinner } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import ArchivedCall from "./ArchivedCall.svelte";
  import { cost, tokens, truncated } from "./format";
  import MessageActions from "./MessageActions.svelte";
  import { t } from "./messages";
  import Reasoning from "./Reasoning.svelte";
  import ToolTrace from "./ToolTrace.svelte";
  import Self from "./TurnView.svelte";
  import { awaitedLabel, botLabel } from "./tools";

  /**
   * `nested`: what a consulted bot did; once over, it is folded on one line.
   * `awaited`: what works in the background. `whole`: the folded call, opened.
   */
  let {
    turn,
    nested = false,
    awaited = [],
    whole = false,
  }: { turn: Turn; nested?: boolean; awaited?: Awaited[]; whole?: boolean } = $props();

  const running = $derived(turn.status === "running");
  const waiting = $derived(turn.blocks.some((b) => b.kind === "tool" && b.permission?.waiting));
  const avatar = $derived<AvatarState>(
    turn.status === "error" ? "error" : !running ? "idle" : waiting ? "permission" : "stream",
  );
  const used = $derived(turn.usage && tokens(turn.usage));
  const written = $derived(
    turn.blocks
      .filter((b) => b.kind === "text")
      .map((b) => b.text)
      .join("\n\n")
      .trim(),
  );
</script>

{#if nested && !running && !whole}
  <ArchivedCall {turn}><Self {turn} nested whole /></ArchivedCall>
{:else}
<article class:nested>
  <!-- Opened from its folded line, the call is already named. -->
  {#if !whole || running}
  <header>
    <BotFrame size={nested ? "xs" : "sm"}>
      <Avatar bot={copyOf(turn.bot)?.bot ?? turn.bot} state={avatar} size={nested ? 14 : 18} />
    </BotFrame>
    <strong>
      {#if !nested}{turn.bot}{:else if copyOf(turn.bot)}{botLabel(turn.bot)}{:else}
        {t("consulted", { bot: turn.bot })}
      {/if}
    </strong>
    {#if nested && running}<Chip tone="ok">{t("status_running")}</Chip>{/if}
  </header>
  {/if}

  <div class="blocks">
    {#each turn.blocks as block, i (i)}
      {#if block.kind === "text"}
        <Markdown source={block.text} />
        {#if running && i === turn.blocks.length - 1}
          <span class="caret" aria-hidden="true"></span>
        {/if}
      {:else if block.kind === "reasoning"}
        <Reasoning text={block.text} live={running && i === turn.blocks.length - 1} />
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
    {#if running && awaited.length}
      <p class="muted row" role="status">
        <Spinner size={12} />{t("awaited", { bots: visible(awaited.map(awaitedLabel).join(", ")) })}
      </p>
    {:else if running && turn.blocks.length === 0}
      <p class="muted row"><Spinner size={12} />{t("thinking_wait", { bot: botLabel(turn.bot) })}</p>
    {/if}
  </div>

  {#if !nested && !running && written}
    <MessageActions text={written} />
  {/if}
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
{/if}

<style>
  article {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    min-width: 0;
  }
  /* Narrow indent: consulted bots can consult others, on a phone too. */
  .nested {
    padding-left: var(--space-2);
    border-left: var(--space-hair) solid var(--accent);
  }
  header,
  footer {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  footer {
    column-gap: var(--space-4);
    font-size: var(--text-xs);
  }
  .blocks {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    min-width: 0;
  }
  @media (prefers-reduced-motion: no-preference) {
    :root:not([data-motion="reduced"]) .caret {
      animation: pulse 1s ease-in-out infinite alternate;
    }
  }
  @keyframes pulse {
    to {
      opacity: 0.25;
    }
  }
  .caret {
    width: var(--space-1);
    height: 1em;
    margin-top: calc(-1 * var(--space-2));
    border-radius: var(--radius-pill);
    background: var(--accent);
  }
  .divider {
    color: var(--text-3);
    font-size: var(--text-xs);
    text-align: center;
  }
  .notice {
    padding: var(--space-3);
    border-radius: var(--radius-sm);
    background: var(--accent-soft);
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }
  .error {
    background: var(--danger-soft);
    color: var(--danger);
  }
</style>
