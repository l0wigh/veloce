<script lang="ts">
  import type { BotDetails } from "../../lib/proto/BotDetails";
  import { router } from "../../lib/router/router.svelte";
  import { bots, session } from "../../lib/stores";
  import {
    Avatar, Button, Card, Chip, EmptyState, Icon, Page, showError, Spinner,
  } from "../../lib/ui";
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

  const sorted = $derived([...bots.names].sort((a, b) => a.localeCompare(b)));
</script>

{#snippet who(name: string, bot: BotDetails | null | undefined)}
  <Avatar bot={name} size={28} />
  <span class="words">
    <strong>{name}</strong>
    {#if bot}<small class="muted">{bot.spec.model}</small>{/if}
  </span>
  {#if bot?.project}<Chip tone="info">{t("project")}</Chip>{/if}
{/snippet}

<Page title={t("title")}>
  {#snippet actions()}
    {#if session.can("bot.get") && session.can("bot.update")}
      <Button small onclick={() => router.navigate("/rights")}>{t("rights")}</Button>
    {/if}
    {#if session.can("bot.create")}
      <Button variant="primary" small onclick={() => router.navigate("/bots/new")}>
        <Icon name="plus" size={14} />{t("new_bot")}
      </Button>
    {/if}
  {/snippet}

  {#if !bots.loaded}
    <Spinner />
  {:else if sorted.length === 0}
    <EmptyState title={t("none_title")} message={t("none")}>
      {#if session.can("bot.create")}
        <Button variant="primary" onclick={() => router.navigate("/bots/new")}>
          {t("new_bot")}
        </Button>
      {/if}
    </EmptyState>
  {:else}
    <ul class="stack">
      {#each sorted as name (name)}
        {@const bot = details[name]}
        <li>
          <Card class="bot-row">
            {#if session.can("bot.get")}
              <a href="/bots/{name}" onclick={router.follow}>
                {@render who(name, bot)}<Icon name="chevron" />
              </a>
            {:else}
              <div class="who">{@render who(name, bot)}</div>
            {/if}
            <!-- Not before knowing that the bot is not a project's. -->
            {#if session.can("bot.delete") && (!session.can("bot.get") || bot === null || bot?.project === false)}
              <Button
                variant="ghost"
                small
                aria-label={t("delete_one", { name })}
                title={t("delete")}
                onclick={() => (deleting = name)}
              >
                <Icon name="trash" />
              </Button>
            {/if}
          </Card>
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
    list-style: none;
  }
  li :global(.bot-row) {
    display: flex;
    align-items: center;
    gap: var(--v-space-2);
    padding: var(--v-space-2) var(--v-space-3);
  }
  a,
  .who {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--v-space-3);
    min-width: 0;
    min-height: var(--v-touch);
    color: inherit;
    text-decoration: none;
  }
  .words {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  strong,
  small {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
</style>
