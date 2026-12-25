<script lang="ts">
  import type { BotDetails } from "../../lib/proto/BotDetails";
  import { router } from "../../lib/router/router.svelte";
  import { bots, session } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, Chip, EmptyState, Icon, Loading, Notice, Page, showError, } from "../../lib/ui";
  import { isOne } from "../../lib/i18n";
  import DeleteBot from "./DeleteBot.svelte";
  import { t } from "./messages";

  /** `null`: this bot could not be read; it can still be deleted. */
  let details = $state<Record<string, BotDetails | null>>({});
  let deleting = $state<string | null>(null);

  // The command line may have changed the bots.
  $effect(() => {
    if (session.info) void bots.refresh().catch(showError);
  });

  $effect(() => {
    if (!session.can("bot.get")) return;
    for (const name of bots.names) {
      bots.get(name).then(
        (d) => (details[name] = d),
        () => (details[name] = null),
      );
    }
  });

  let checking = $state(false);
  /** After the file of a damaged bot was corrected. */
  async function recheck() {
    checking = true;
    await bots.refresh().catch(showError);
    checking = false;
  }

  /** What the bot is good at: the first line of its personality. */
  const about = (bot: BotDetails) =>
    (bot.persona_text ?? "").trim().split("\n")[0].replace(/^#+\s*/, "");

  const sorted = $derived([...bots.names].sort((a, b) => a.localeCompare(b)));
</script>

{#snippet who(name: string, bot: BotDetails | null | undefined)}
  <span class="top">
    <strong>{name}</strong>
    {#if bot?.spec.role}<Chip>{bot.spec.role}</Chip>{/if}
    {#if bot}<Chip>{bot.spec.model}</Chip>{/if}
    {#if bot?.project}<Chip tone="info">{t("project")}</Chip>{/if}
    {#if bot === null}<Chip tone="danger">{t("unreadable")}</Chip>{/if}
  </span>
  {#if bot}
    {@const servers = bot.spec.mcp?.length ?? 0}
    {#if about(bot)}<span class="about">{about(bot)}</span>{/if}
    <small>
      <span class:risky={bot.spec.policy === "yolo"}>{t(`asks_${bot.spec.policy}`)}</span>
      · {t(isOne(servers) ? "mcp_one" : "mcp_many", { n: servers })}
    </small>
  {/if}
{/snippet}

{#snippet body(name: string, bot: BotDetails | null | undefined)}
  <BotFrame size="lg" bot={name}><Avatar bot={name} size={36} /></BotFrame>
  <span class="text">{@render who(name, bot)}</span>
{/snippet}

<Page title={t("title")}>
  {#snippet actions()}
    {#if session.can("bot.get") && session.can("bot.update")}
      <Button aria-label={t("rights")} onclick={() => router.navigate("/rights")}>
        <span class="wide">{t("rights")}</span><span class="narrow">{t("rights_short")}</span>
      </Button>
    {/if}
    {#if session.can("bot.create")}
      <Button variant="primary" aria-label={t("new_bot")} onclick={() => router.navigate("/bots/new")}>
        <Icon name="plus" size={14} /><span class="wide">{t("new_bot")}</span>
      </Button>
    {/if}
  {/snippet}

  {#each Object.entries(bots.broken) as [name, why] (name)}
    <Notice tone="danger" role="alert">
      <strong>{t("broken", { name })}</strong>
      <span class="why">{why}</span>
      <span class="fix">{t("broken_hint")}</span>
      {#snippet action()}
        <Button small busy={checking} onclick={recheck}>{t("recheck")}</Button>
      {/snippet}
    </Notice>
  {/each}

  {#if !bots.loaded}
    <Loading />
  {:else if sorted.length === 0}
    <EmptyState title={t("none_title")} message={t("none")}>
      {#if session.can("bot.create")}
        <Button variant="primary" onclick={() => router.navigate("/bots/new")}>
          {t("new_bot")}
        </Button>
      {/if}
    </EmptyState>
  {:else}
    <ul>
      {#each sorted as name (name)}
        {@const bot = details[name]}
        <li>
          {#if session.can("bot.get")}
            <a class="body" href="/bots/{name}" onclick={router.follow}>
              {@render body(name, bot)}
              <Icon name="chevron" />
            </a>
          {:else}
            <div class="body">{@render body(name, bot)}</div>
          {/if}
          <!-- Not before knowing that the bot is not a project's. -->
          {#if session.can("bot.delete") && (!session.can("bot.get") || bot === null || bot?.project === false)}
            <Button
              icon
              aria-label={t("delete_one", { name })}
              title={t("delete")}
              onclick={() => (deleting = name)}
            >
              <Icon name="trash" />
            </Button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</Page>

{#if deleting}
  <DeleteBot name={deleting} onclose={() => (deleting = null)} />
{/if}

<style>
  ul {
    margin: 0;
    padding: 0;
    border-top: var(--hairline) solid var(--border);
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding-right: var(--space-1);
    border-bottom: var(--hairline) solid var(--border);
  }
  .body {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
    padding: var(--space-3) var(--space-1);
    color: inherit;
    text-decoration: none;
  }
  .body > :global(svg) {
    color: var(--text-3);
  }
  @media (hover: hover) and (pointer: fine) {
    li:has(a:hover) {
      background: var(--surface);
    }
  }
  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .top {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  /* A long model name is cut, not the page widened. */
  .top > :global(.chip) {
    display: block;
    max-width: 100%;
    overflow: hidden;
    line-height: 22px;
    text-overflow: ellipsis;
  }
  strong {
    min-width: 0;
    font-size: var(--text-md);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .about {
    overflow: hidden;
    color: var(--text-2);
    font-size: var(--text-sm);
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  small {
    color: var(--text-3);
    font-size: var(--text-xs);
  }
  .risky {
    color: var(--danger-text);
  }
  .why {
    display: block;
    margin-top: var(--space-1);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .fix {
    display: block;
    margin-top: var(--space-1);
    font-size: var(--text-sm);
  }
  .narrow {
    display: none;
  }
  @media (max-width: 799px) {
    .wide {
      display: none;
    }
    .narrow {
      display: inline;
    }
  }
</style>
