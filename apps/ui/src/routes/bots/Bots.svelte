<script lang="ts">
  import type { BotDetails } from "../../lib/proto/BotDetails";
  import { router } from "../../lib/router/router.svelte";
  import { bots, session } from "../../lib/stores";
  import {
    Avatar, BotFrame, Button, Chip, EmptyState, Icon, ListRow, Loading, Notice, Page, showError, } from "../../lib/ui";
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
  <strong>{name}{#if bot?.spec.role}<span class="role muted"> · {bot.spec.role}</span>{/if}</strong>
  {#if bot}<small class="muted">{bot.spec.model}</small>{/if}
{/snippet}

{#snippet face(name: string)}
  <BotFrame size="lg" bot={name}><Avatar bot={name} size={28} /></BotFrame>
{/snippet}

<Page title={t("title")}>
  {#snippet actions()}
    {#if session.can("bot.get") && session.can("bot.update")}
      <Button onclick={() => router.navigate("/rights")}>{t("rights")}</Button>
    {/if}
    {#if session.can("bot.create")}
      <Button variant="primary" onclick={() => router.navigate("/bots/new")}>
        <Icon name="plus" size={14} />{t("new_bot")}
      </Button>
    {/if}
  {/snippet}

  {#each Object.entries(bots.broken) as [name, why] (name)}
    <Notice tone="danger" role="alert">
      <strong>{t("broken", { name })}</strong>
      <span class="why">{why}</span>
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
        <ListRow href={session.can("bot.get") ? `/bots/${name}` : undefined}>
          {#snippet leading()}{@render face(name)}{/snippet}
          {@render who(name, bot)}
          {#snippet trailing()}
            {#if bot?.project}<Chip tone="info">{t("project")}</Chip>{/if}
            <!-- Not before knowing that the bot is not a project's. -->
            {#if session.can("bot.delete") && (!session.can("bot.get") || bot === null || bot?.project === false)}
              <Button
               
                small
                aria-label={t("delete_one", { name })}
                title={t("delete")}
                onclick={() => (deleting = name)}
              >
                <Icon name="trash" />
              </Button>
            {:else if session.can("bot.get")}
              <Icon name="chevron" />
            {/if}
          {/snippet}
        </ListRow>
      {/each}
    </ul>
  {/if}
</Page>

{#if deleting}
  <DeleteBot name={deleting} onclose={() => (deleting = null)} />
{/if}

<style>
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .why {
    display: block;
    margin-top: var(--space-1);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .role {
    font-weight: 400;
  }
  ul strong,
  small {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
</style>
