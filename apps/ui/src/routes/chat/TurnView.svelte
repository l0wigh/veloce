<script lang="ts">
  import type { AvatarState } from "../../lib/avatar/look";
  import { bots } from "../../lib/stores";
  import { copyOf, type Awaited, type ToolBlock, type Turn } from "../../lib/stores/transcript";
  import { Avatar, BotFrame, Chip, CopyButton, Markdown, PixelIcon, ScrollX, Spinner } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import ArchivedCall from "./ArchivedCall.svelte";
  import { questionOf, type Asked } from "./calls";
  import Cartouche from "./Cartouche.svelte";
  import { cost, tokens, truncated } from "./format";
  import { readLearned, type Kind } from "./learned";
  import MessageActions from "./MessageActions.svelte";
  import { t } from "./messages";
  import PlanCard from "./PlanCard.svelte";
  import type { Card } from "./plans";
  import QuestionCard from "./QuestionCard.svelte";
  import { GOAL_DONE } from "./goals";
  import { ASK, type Series } from "./questions";
  import Reasoning from "./Reasoning.svelte";
  import { sentFile, shownImage, type Artifact } from "./shown";
  import ArtifactCard from "./ArtifactCard.svelte";
  import SentFileCard from "./SentFileCard.svelte";
  import ShownImage from "./ShownImage.svelte";
  import ToolTrace from "./ToolTrace.svelte";
  import Self from "./TurnView.svelte";
  import McpLine from "./McpLine.svelte";
  import { mcpNotice } from "./mcpNotice";
  import { baseName, cleanText, lookOf } from "./toolkit";
  import { awaitedLabel, botLabel, describe, title } from "./tools";

  /**
   * `nested`: what a consulted bot did; once over, it is folded on one line.
   * `awaited`: what works in the background. `whole`: the folded call, opened.
   */
  let {
    turn,
    nested = false,
    awaited = [],
    whole = false,
    ask,
    call,
    plan,
    asked,
    artifacts,
  }: {
    turn: Turn;
    nested?: boolean;
    awaited?: Awaited[];
    whole?: boolean;
    ask?: Asked;
    call?: ToolBlock;
    /** The plan and report cards of the thread, by call id; `running`: a turn is under way. */
    plan?: { id: number; cards: Map<string, Card>; running: boolean };
    /** The series of `ask_user` of the thread, by call id: they are cards, not tool calls. */
    asked?: { id: number; series: Map<string, Series>; running: boolean };
    /** The pages shown by `show_html`, by call id, with their version. */
    artifacts?: Map<string, Artifact>;
  } = $props();

  const running = $derived(turn.status === "running");
  const waiting = $derived(turn.blocks.some((b) => b.kind === "tool" && b.permission?.waiting));
  const avatar = $derived<AvatarState>(
    turn.status === "error" ? "error" : !running ? "idle" : waiting ? "permission" : "stream",
  );
  /** The tool that taught it, for a lesson drawn from the reflection. */
  const TAUGHT: Record<Kind, string> = { memory: "memory_save", skill: "skill_write", upgrade: "bot_configure" };
  const used = $derived(turn.usage && tokens(turn.usage));
  const written = $derived(
    turn.blocks
      .filter((b) => b.kind === "text")
      .map((b) => b.text)
      .join("\n\n")
      .trim(),
  );
</script>

{#if nested && !whole}
  <ArchivedCall {turn} {call}><Self {turn} nested whole {ask} /></ArchivedCall>
{:else}
<article class:nested class:whole>
  {#if !nested}
  <header>
    <BotFrame size="md" bot={copyOf(turn.bot)?.bot ?? turn.bot}>
      <Avatar bot={copyOf(turn.bot)?.bot ?? turn.bot} state={avatar} size={24} />
    </BotFrame>
    <strong>{turn.bot}</strong>
    {#if bots.roles[copyOf(turn.bot)?.bot ?? turn.bot]}
      <span class="role muted">{bots.roles[copyOf(turn.bot)?.bot ?? turn.bot]}</span>
    {/if}
  </header>
  {/if}

  <div class="blocks" class:rail={whole}>
    {#if whole && ask?.question}
      <div class="step">
        <div class="k">{t("call_request", { bot: ask.from })}</div>
        <div class="v">{visible(ask.question)}</div>
      </div>
    {/if}
    {#each turn.blocks as block, i (i)}
      {#if block.kind === "text"}
        {#if whole}
          <div class="step">
            <div class="k">{t("call_reply", { bot: botLabel(turn.bot) })}</div>
            <Markdown source={block.text} copy />
          </div>
        {:else}
          <Markdown source={block.text} copy />
        {/if}
        {#if running && i === turn.blocks.length - 1}
          <span class="caret" aria-hidden="true"></span>
        {/if}
      {:else if block.kind === "reasoning"}
        <Reasoning text={block.text} bot={turn.bot} look={turn.look} live={running && i === turn.blocks.length - 1} />
      {:else if block.kind === "tool"}
        {@const image = shownImage(block)}
        {@const file = sentFile(block)}
        {@const planned = plan?.cards.get(block.callId)}
        {@const series = block.name === ASK ? asked?.series.get(block.callId) : undefined}
        {#if planned && plan}
          <PlanCard card={planned} id={plan.id} running={plan.running} />
        {:else if series && asked}
          <QuestionCard {series} id={asked.id} bot={turn.bot} running={asked.running} />
        {:else if block.name === GOAL_DONE && !block.result?.isError}
          <!-- The report is the card of the goal, below the turn; a refused one says why. -->
        {:else if block.name === ASK && !block.result}
          <!-- Still being written: the card comes with the result of the call. -->
        {:else if image}
          <ShownImage {image} />
        {:else if file}
          <SentFileCard {file} />
        {:else if artifacts?.get(block.callId)}
          <ArtifactCard artifact={artifacts.get(block.callId)!} />
        {:else}
          <ToolTrace {block} {running} delegated={!!block.delegated} />
        {/if}
        {#if block.delegated}
          <Self turn={block.delegated} nested call={block} ask={{ from: turn.bot, question: questionOf(block.args) }} />
        {/if}
      {:else if block.kind === "delegated"}
        <Self turn={block.turn} nested ask={{ from: turn.bot }} />
      {:else if block.kind === "learned"}
        {@const learned = readLearned(block)}
        {@const tool = block.tool ?? TAUGHT[learned.kind]}
        {@const look = lookOf(baseName(tool))}
        <Cartouche
          family={look.family}
          variant={look.variant}
          label={title(describe(tool, {}))}
          summary={visible(cleanText(learned.subject))}
          state="done"
          celebrate={!!block.live}
        >
          {#snippet lcd()}<PixelIcon name={look.icon} />{/snippet}
          <div class="learned">
            {#if learned.subject}<ScrollX><pre>{visible(learned.subject)}</pre></ScrollX>{/if}
            {#if learned.result}<p>{visible(learned.result)}</p>{/if}
            <CopyButton text={[learned.subject, learned.result].filter(Boolean).join("\n")} />
          </div>
        </Cartouche>
      {:else if block.kind === "compacted"}
        <p class="divider">{t("compacted", { n: block.messages })}</p>
      {:else if block.kind === "warning"}
        {@const mcp = mcpNotice(block.message)}
        {#if mcp}
          <McpLine notice={mcp} />
        {:else}
          <p class="notice">{t("warning")} : {visible(block.message)}</p>
        {/if}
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
    {:else if running && turn.compacting}
      <p class="muted row" role="status"><Spinner size={12} />{t("compacting")}</p>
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
    gap: 10px;
    min-width: 0;
  }
  header,
  footer {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  header strong {
    font-size: var(--text-sm);
    font-weight: 600;
  }
  header .role {
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--text-xs);
  }
  footer {
    column-gap: var(--space-3);
    font-size: var(--text-xs);
  }
  .blocks {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  /* Cartridges that follow each other sit 6px apart, not 10. */
  .blocks > :global(.cartouche + .cartouche) {
    margin-top: -4px;
  }
  .learned {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-2);
    padding: var(--space-2) 10px 10px;
    color: var(--text-2);
    font-size: var(--text-xs);
  }
  .learned :global(.scroll-x) {
    width: 100%;
  }
  .learned pre {
    margin: 0;
    font-family: var(--font-mono);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .learned p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  /* An exchange, opened: its steps stacked, spaced, with no rail. */
  .rail {
    gap: 9px;
  }
  .step {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .k {
    color: var(--text-3);
    font-size: var(--text-2xs);
    font-weight: 600;
  }
  .v {
    color: var(--text-1);
    font-size: var(--text-ui);
    line-height: 1.48;
    overflow-wrap: anywhere;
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
