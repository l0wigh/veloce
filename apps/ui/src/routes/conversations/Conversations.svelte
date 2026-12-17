<script lang="ts">
  import Avatar from "../../lib/avatar/Avatar.svelte";
  import { router } from "../../lib/router/router.svelte";
  import ProcessesButton from "../../lib/shell/ProcessesButton.svelte";
  import UpdateButton from "../../lib/shell/UpdateButton.svelte";
  import { bots, conversations, session } from "../../lib/stores";
  import { Button, Chip, confirm, EmptyState, Page, showError, Spinner } from "../../lib/ui";
  import type { Conversation } from "../../lib/proto/Conversation";
  import { botCounts } from "./format";
  import { t } from "./messages";
  import Row from "./Row.svelte";
  import RenameModal from "./RenameModal.svelte";

  let filter = $state<string | null>(null);
  let renaming = $state.raw<Conversation | null>(null);
  let now = $state(Date.now());

  const counts = $derived(botCounts(conversations.list));
  // The filtered bot may lose its last conversation.
  const active = $derived(counts.some(([bot]) => bot === filter) ? filter : null);
  const shown = $derived(
    active === null ? conversations.list : conversations.list.filter((c) => c.bot === active),
  );
  const canCreate = $derived(session.can("conversation.create"));
  const noBot = $derived(bots.loaded && bots.names.length === 0);

  // Keeps the relative dates true.
  $effect(() => {
    const timer = setInterval(() => (now = Date.now()), 30_000);
    return () => clearInterval(timer);
  });

  async function remove(c: Conversation) {
    const ok = await confirm({
      title: t("delete_title"),
      message: t("delete_message", { title: c.title || t("untitled") }),
      confirmLabel: t("delete"),
      danger: true,
    });
    if (ok) await conversations.remove(c.id).catch(showError);
  }
</script>

<Page title={t("title")}>
  {#snippet actions()}
    <ProcessesButton place="topbar" />
    <UpdateButton place="topbar" />
    {#if canCreate && conversations.list.length > 0}
      <Button variant="primary" onclick={() => router.navigate("/new")}>+ {t("new")}</Button>
    {/if}
  {/snippet}

  {#if !conversations.loaded}
    <div class="center"><Spinner /></div>
  {:else if conversations.list.length === 0}
    {#if noBot && session.can("bot.create")}
      <EmptyState title={t("no_bot_title")} message={t("no_bot_message")}>
        <Button variant="primary" onclick={() => router.navigate("/bots/new")}>
          {t("create_bot")}
        </Button>
      </EmptyState>
    {:else}
      <EmptyState title={t("empty_title")} message={t("empty_message")}>
        {#if canCreate}
          <Button variant="primary" onclick={() => router.navigate("/new")}>{t("start")}</Button>
        {/if}
      </EmptyState>
    {/if}
  {:else}
    {#if counts.length > 1}
      <div class="filters" role="group" aria-label={t("filter")}>
        <Chip selected={active === null} onclick={() => (filter = null)}>
          {t("all")} ({conversations.list.length})
        </Chip>
        {#each counts as [bot, count] (bot)}
          <Chip selected={active === bot} onclick={() => (filter = bot)}>
            <Avatar {bot} size={16} />{bot} ({count})
          </Chip>
        {/each}
      </div>
    {/if}
    <ul>
      {#each shown as c (c.id)}
        <Row
          conversation={c}
          state={conversations.state(c.id)}
          {now}
          onrename={session.can("conversation.rename") ? () => (renaming = c) : undefined}
          ondelete={session.can("conversation.delete") ? () => void remove(c) : undefined}
        />
      {/each}
    </ul>
  {/if}
</Page>

{#if renaming}
  <RenameModal conversation={renaming} onclose={() => (renaming = null)} />
{/if}

<style>
  .center {
    display: flex;
    justify-content: center;
    padding: var(--v-space-6);
  }
  .filters {
    display: flex;
    flex-wrap: wrap;
    gap: var(--v-space-2);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--v-space-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
</style>
