<script lang="ts">
  import type { AvatarState } from "../../lib/avatar/identity";
  import { copyOf, type Awaited, type Turn } from "../../lib/stores/transcript";
  import { Avatar, Chip, Icon, Markdown, Spinner } from "../../lib/ui";
  import { visible } from "../permissions/visible";
  import Disclosure from "./Disclosure.svelte";
  import { cost, tokens, truncated } from "./format";
  import { t } from "./messages";
  import ToolTrace from "./ToolTrace.svelte";
  import Self from "./TurnView.svelte";
  import { awaitedLabel, botLabel } from "./tools";

  /** `nested`: what a consulted bot did. `awaited`: what works in the background. */
  let { turn, nested = false, awaited = [] }: { turn: Turn; nested?: boolean; awaited?: Awaited[] } =
    $props();

  const running = $derived(turn.status === "running");
  const waiting = $derived(turn.blocks.some((b) => b.kind === "tool" && b.permission?.waiting));
  const avatar = $derived<AvatarState>(
    turn.status === "error" ? "error" : !running ? "idle" : waiting ? "permission" : "stream",
  );
  const used = $derived(turn.usage && tokens(turn.usage));
</script>

<article class:nested>
  <header>
    <Avatar bot={copyOf(turn.bot)?.bot ?? turn.bot} state={avatar} size={nested ? 18 : 24} />
    <strong>
      {#if !nested}{turn.bot}{:else if copyOf(turn.bot)}{botLabel(turn.bot)}{:else}
        {t("consulted", { bot: turn.bot })}
      {/if}
    </strong>
    {#if nested && running}<Chip tone="ok">{t("status_running")}</Chip>{/if}
  </header>

  <div class="blocks">
    {#each turn.blocks as block, i (i)}
      {#if block.kind === "text"}
        <Markdown source={block.text} />
        {#if running && i === turn.blocks.length - 1}
          <span class="caret" aria-hidden="true"></span>
        {/if}
      {:else if block.kind === "reasoning"}
        <Disclosure>
          {#snippet summary()}
            <Icon name="sparkles" size={14} />
            {#if running && i === turn.blocks.length - 1}
              <span class="live">{t("thinking_live")}</span>
            {:else}
              {t("thinking")}
            {/if}
          {/snippet}
          <Markdown source={block.text} />
        </Disclosure>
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
  @media (prefers-reduced-motion: no-preference) {
    .live {
      background: linear-gradient(
          90deg,
          var(--v-muted) 30%,
          var(--v-ink) 50%,
          var(--v-muted) 70%
        )
        0 0 / 200% 100%;
      background-clip: text;
      -webkit-background-clip: text;
      color: transparent;
      animation: shimmer 1.8s linear infinite;
    }
    .caret {
      animation: pulse 1s ease-in-out infinite alternate;
    }
  }
  @keyframes shimmer {
    from {
      background-position: 100% 0;
    }
    to {
      background-position: -100% 0;
    }
  }
  @keyframes pulse {
    to {
      opacity: 0.25;
    }
  }
  .caret {
    width: 3px;
    height: 1em;
    margin-top: calc(-1 * var(--v-space-2));
    border-radius: var(--v-radius-pill);
    background: var(--v-accent);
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
